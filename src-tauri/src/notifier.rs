//! Shell notifier: notification row → toast spec → XML → WinRT → sound
//! (SHELL-05, D-08, D-09, D-10, D-12).
//!
//! The id of the `notifications` row created first is the single-use token
//! carried by the toast's `mornfold://act/*` buttons. XML is always built by
//! core (`toast_xml`); this module never formats XML itself.

use std::path::{Path, PathBuf};

use mornfold_core::i18n::Catalog;
use mornfold_core::notify::{
    ActAction, DeepLink, MuteDuration, Notifier, NotifyError, Route, SoundPlan, ToastAudio,
    ToastButton, ToastSpec, sound, store, toast_xml,
};
use tauri::path::BaseDirectory;
use tauri::{AppHandle, Manager};

use crate::error::AppError;
use crate::state::AppState;
use crate::status;

/// Bundled notification sound (tauri.conf.json `bundle.resources`).
const WAV_RESOURCE: &str = "sounds/mornfold-ping.wav";

/// Buttons a toast may carry (at most two per toast).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// "Aç": opens the notification's route.
    Open,
    /// "Sessize al": mutes notification sounds for one hour.
    Mute,
    /// "Yeniden başlat": installs a ready update (plan 01-16).
    RestartUpdate,
}

/// One notification to record and show.
#[derive(Debug, Clone)]
pub struct NotificationRequest {
    /// Sound/settings source (`mornfold_core::notify::KNOWN_SOURCES`).
    pub source: &'static str,
    pub title: String,
    pub body: String,
    /// Where a click on the toast body leads.
    pub route: Route,
    pub buttons: Vec<ButtonKind>,
}

/// Displays toasts for this app. Implements the core [`Notifier`] trait so
/// future core callers share the same display path.
pub struct ShellNotifier {
    aumid: String,
}

impl ShellNotifier {
    /// A notifier using the AUMID that fits this executable.
    pub fn for_app(app: &AppHandle) -> Self {
        #[cfg(windows)]
        let aumid = crate::win::toast::aumid(app);
        #[cfg(not(windows))]
        let aumid = app.config().identifier.clone();
        Self { aumid }
    }

    /// The AppUserModelID toasts are shown under.
    pub fn aumid(&self) -> &str {
        &self.aumid
    }
}

impl Notifier for ShellNotifier {
    fn show(&self, spec: &ToastSpec) -> Result<(), NotifyError> {
        let xml = toast_xml(spec)?;
        #[cfg(windows)]
        {
            crate::win::toast::show(&self.aumid, &xml)
                .map_err(|e| NotifyError::Platform(e.to_string()))
        }
        #[cfg(not(windows))]
        {
            // No toast system on the Linux dev box: the log line stands in.
            log::info!(
                "bildirim (geliştirme): {} [{} bayt, {}]",
                spec.title,
                xml.len(),
                self.aumid
            );
            Ok(())
        }
    }
}

/// Picks the AUMID for an executable directory: dev/CI builds running from
/// `…\target\debug` or `…\target\release` (case-insensitive) use `dev_aumid`,
/// everything else (the installed app) uses `identifier` (Pitfall 1).
/// Pure so it is unit-tested on Linux; only `win::toast` calls it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn aumid_for(exe_dir: &str, identifier: &str, dev_aumid: &str) -> String {
    let dir = exe_dir
        .trim_end_matches(['\\', '/'])
        .replace('/', "\\")
        .to_ascii_lowercase();
    if dir.ends_with("\\target\\debug") || dir.ends_with("\\target\\release") {
        dev_aumid.to_owned()
    } else {
        identifier.to_owned()
    }
}

/// Builds the toast spec for notification `id`. Every link carries `id`:
/// the body marks it read, the act buttons consume it as a token.
pub(crate) fn build_spec(
    id: &str,
    req: &NotificationRequest,
    audio: ToastAudio,
    cat: &Catalog,
) -> ToastSpec {
    let buttons = req
        .buttons
        .iter()
        .map(|kind| match kind {
            ButtonKind::Open => ToastButton {
                label: cat.t("toast.action.open"),
                link: DeepLink::Open {
                    route: req.route,
                    notification_id: Some(id.to_owned()),
                },
            },
            ButtonKind::Mute => ToastButton {
                label: cat.t("toast.action.mute"),
                link: DeepLink::Act {
                    action: ActAction::Mute {
                        duration: MuteDuration::OneHour,
                    },
                    notification_id: id.to_owned(),
                },
            },
            ButtonKind::RestartUpdate => ToastButton {
                label: cat.t("toast.action.restart"),
                link: DeepLink::Act {
                    action: ActAction::Update,
                    notification_id: id.to_owned(),
                },
            },
        })
        .collect();
    ToastSpec {
        notification_id: id.to_owned(),
        title: req.title.clone(),
        body: req.body.clone(),
        launch: DeepLink::Open {
            route: req.route,
            notification_id: Some(id.to_owned()),
        },
        buttons,
        audio,
    }
}

/// Sound plan when the bundled WAV cannot be found: custom audio would
/// point at nothing and the app has nothing to play, so fall back to the
/// Windows default sound (or stay silent if sound is off for this toast).
pub(crate) fn without_wav(plan: SoundPlan) -> SoundPlan {
    let toast_audio = match plan.toast_audio {
        ToastAudio::Silent if !plan.app_should_play => ToastAudio::Silent,
        _ => ToastAudio::Default,
    };
    SoundPlan {
        toast_audio,
        app_should_play: false,
    }
}

fn notify_err(e: impl std::fmt::Display) -> AppError {
    AppError::Notify(e.to_string())
}

/// Resolves the bundled WAV, if it exists on disk.
fn wav_path(app: &AppHandle) -> Option<PathBuf> {
    match app.path().resolve(WAV_RESOURCE, BaseDirectory::Resource) {
        Ok(path) if path.is_file() => Some(path),
        Ok(path) => {
            log::warn!("bildirim sesi bulunamadı: {}", path.display());
            None
        }
        Err(e) => {
            log::warn!("bildirim sesi yolu çözülemedi: {e}");
            None
        }
    }
}

/// Records a notification, shows its toast and plays the sound. Returns the
/// notification id.
pub async fn send(app: &AppHandle, req: NotificationRequest) -> Result<String, AppError> {
    let state = app.state::<AppState>();
    let pool = &state.pool;
    let now = state.clock.now_ms();

    // (1) The row id is the single-use token for the act buttons.
    let id = store::create(pool, req.source, &req.title, &req.body, req.route, now)
        .await
        .map_err(notify_err)?;

    // (3) Sound: strategy A puts the WAV in the toast, B plays it here.
    let settings = sound::load(pool).await.map_err(notify_err)?;
    let wav = wav_path(app);
    let plan = match &wav {
        Some(path) => {
            let uri = sound::file_uri(&path.to_string_lossy());
            sound::decide(&settings, req.source, now, &uri)
        }
        None => without_wav(sound::decide(&settings, req.source, now, "")),
    };

    // (2) + (4) + (5) Spec → core XML → WinRT.
    let spec = build_spec(&id, &req, plan.toast_audio.clone(), Catalog::turkish());
    let notifier = ShellNotifier::for_app(app);
    notifier.show(&spec).map_err(notify_err)?;
    if plan.app_should_play
        && let Some(path) = &wav
    {
        play_if_allowed(notifier.aumid(), path);
    }

    // (6) The unread count changed: refresh the tray dot and the Durum page.
    status::publish(app).await;
    Ok(id)
}

/// Strategy B: plays the WAV only when Windows shows our toasts and the
/// user currently accepts notifications.
#[cfg(windows)]
fn play_if_allowed(aumid: &str, path: &Path) {
    if crate::win::toast::toasts_enabled(aumid)
        && crate::win::sound::windows_accepts_notifications()
    {
        crate::win::sound::play(path);
    }
}

#[cfg(not(windows))]
fn play_if_allowed(_aumid: &str, path: &Path) {
    log::info!("bildirim sesi (geliştirme): {}", path.display());
}

/// Marks every notification read and, when anything changed, publishes a
/// status snapshot so the tray unread dot and tooltip clear (D-12).
pub async fn mark_all_read_and_publish(app: AppHandle) -> Result<u32, AppError> {
    let Some(state) = app.try_state::<AppState>() else {
        return Ok(0);
    };
    let now = state.clock.now_ms();
    let changed = store::mark_all_read(&state.pool, now).await?;
    if changed > 0 {
        status::publish(&app).await;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEV: &str = "dev-aumid";
    const ID: &str = "com.mornfold.desktop";

    #[test]
    fn aumid_dev_build_dirs() {
        assert_eq!(aumid_for(r"C:\src\Tempo\target\debug", ID, DEV), DEV);
        assert_eq!(aumid_for(r"C:\src\Tempo\TARGET\Release\", ID, DEV), DEV);
        assert_eq!(
            aumid_for(
                r"D:\a\Tempo\Tempo\target\x86_64-pc-windows-msvc\release",
                ID,
                ID
            ),
            ID
        );
    }

    #[test]
    fn aumid_installed_dirs() {
        assert_eq!(
            aumid_for(r"C:\Users\Ömer\AppData\Local\Mornfold", ID, DEV),
            ID
        );
        assert_eq!(aumid_for(r"C:\Program Files\Mornfold", ID, DEV), ID);
        assert_eq!(aumid_for("", ID, DEV), ID);
    }

    fn request(buttons: Vec<ButtonKind>) -> NotificationRequest {
        NotificationRequest {
            source: "system",
            title: "Başlık".into(),
            body: "Gövde".into(),
            route: Route::Settings,
            buttons,
        }
    }

    #[test]
    fn spec_links_carry_the_token() {
        let cat = Catalog::turkish();
        let spec = build_spec(
            "01J0000000000000000000000A",
            &request(vec![ButtonKind::Open, ButtonKind::Mute]),
            ToastAudio::Silent,
            cat,
        );
        assert_eq!(
            spec.launch.to_url(),
            "mornfold://open/settings?n=01J0000000000000000000000A"
        );
        assert_eq!(spec.buttons.len(), 2);
        assert_eq!(spec.buttons[0].label, cat.t("toast.action.open"));
        assert_eq!(
            spec.buttons[1].link.to_url(),
            "mornfold://act/mute?n=01J0000000000000000000000A&for=1h"
        );
        assert!(toast_xml(&spec).is_ok());
    }

    #[test]
    fn spec_restart_button() {
        let spec = build_spec(
            "01J0000000000000000000000B",
            &request(vec![ButtonKind::RestartUpdate]),
            ToastAudio::Default,
            Catalog::turkish(),
        );
        assert_eq!(
            spec.buttons[0].link.to_url(),
            "mornfold://act/update?n=01J0000000000000000000000B"
        );
    }

    #[test]
    fn missing_wav_falls_back() {
        let custom = SoundPlan {
            toast_audio: ToastAudio::Custom { uri: String::new() },
            app_should_play: false,
        };
        assert_eq!(without_wav(custom).toast_audio, ToastAudio::Default);
        let app_play = SoundPlan {
            toast_audio: ToastAudio::Silent,
            app_should_play: true,
        };
        let plan = without_wav(app_play);
        assert_eq!(plan.toast_audio, ToastAudio::Default);
        assert!(!plan.app_should_play);
        let off = SoundPlan {
            toast_audio: ToastAudio::Silent,
            app_should_play: false,
        };
        assert_eq!(without_wav(off).toast_audio, ToastAudio::Silent);
    }
}
