//! `mornfold://` activation routing (D-08, T-01-14-01, T-01-14-04).
//!
//! Toast clicks reach the app through protocol activation: warm (the
//! deep-link plugin's open-url event, including URLs forwarded from a
//! second instance) or cold (the URL Windows passed on the command line).
//! Every URL is untrusted. It is parsed by the core allowlist, then
//! authorized by the core token store; only then does the shell act, and
//! the only effects are local: navigation, a sound mute, or the update
//! prompt. Incoming URLs are never handed to a shell, a browser or the
//! opener plugin, and nothing here blocks on the async runtime (T-01-14-07).

use std::sync::atomic::Ordering;

use mornfold_core::notify::deeplink::{self, DeepLink, Route};
use mornfold_core::notify::store::{self, Authorized};
use mornfold_core::notify::{MuteDuration, sound};
use mornfold_core::state::UpdateState;
use tauri::{AppHandle, Manager};
use tauri_specta::Event as _;

use crate::events::Navigate;
use crate::state::{AppState, lock};
use crate::{status, window};

/// Settings section for notification and sound preferences.
pub(crate) const SECTION_NOTIFICATIONS: &str = "notifications";
/// Settings section for updates (plan 01-16).
pub(crate) const SECTION_UPDATES: &str = "updates";

/// Longest URL prefix written to the log for a refused link.
const LOG_URL_CHARS: usize = 80;

/// Which Settings section a toast opens, derived from the notification's
/// source: update toasts open Güncellemeler, everything else Bildirimler.
/// Other routes have no sections.
pub(crate) fn section_for(route: Route, source: Option<&str>) -> Option<String> {
    match (route, source) {
        (Route::Settings, Some(SECTION_UPDATES)) => Some(SECTION_UPDATES.to_owned()),
        (Route::Settings, _) => Some(SECTION_NOTIFICATIONS.to_owned()),
        (Route::Home | Route::Status, _) => None,
    }
}

/// Handles `url` on the async runtime. Safe to call from sync callbacks.
pub fn spawn_handle(app: &AppHandle, url: String) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        handle_url(&app, &url).await;
    });
}

/// Parses, authorizes and performs one incoming `mornfold://` URL.
pub async fn handle_url(app: &AppHandle, url: &str) {
    let link = match deeplink::parse(url) {
        Ok(link) => link,
        Err(err) => {
            // A malformed link changes nothing, not even window focus.
            let shown: String = url.chars().take(LOG_URL_CHARS).collect();
            log::warn!("mornfold bağlantısı reddedildi: {err:?} ({shown})");
            return;
        }
    };
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let pool = state.pool.clone();
    let now = state.clock.now_ms();

    let authorized = match store::authorize(&pool, &link, now).await {
        Ok(authorized) => authorized,
        Err(err) => {
            // Replayed, expired or forged act tokens are refused (ACT-05).
            log::info!("bildirim eylemi reddedildi: {err}");
            return;
        }
    };

    match authorized {
        Authorized::Navigate(route) => {
            let source = match &link {
                DeepLink::Open {
                    notification_id: Some(id),
                    ..
                } => match store::source_of(&pool, id).await {
                    Ok(source) => source,
                    Err(e) => {
                        log::warn!("bildirim kaynağı okunamadı: {e}");
                        None
                    }
                },
                _ => None,
            };
            let section = section_for(route, source.as_deref());
            navigate(app, Navigate { route, section });
        }
        Authorized::Mute(duration) => mute(app, &pool, duration, now).await,
        Authorized::Update => {
            // Read into a local: the guard must not live across an await.
            let ready = matches!(*lock(&state.update), UpdateState::Ready { .. });
            if !ready {
                log::info!("güncelleme hazır değil");
            }
            navigate(
                app,
                Navigate {
                    route: Route::Settings,
                    section: Some(SECTION_UPDATES.to_owned()),
                },
            );
        }
    }
}

/// "Sessize al": save the mute first, so the UI's refetch after the
/// Navigate event and the StatusChanged event already sees it.
async fn mute(app: &AppHandle, pool: &sqlx::SqlitePool, duration: MuteDuration, now: i64) {
    let saved = match sound::load(pool).await {
        Ok(settings) => {
            let muted = sound::apply_mute(&settings, duration, now);
            sound::save(pool, &muted, now).await
        }
        Err(e) => Err(e),
    };
    match saved {
        Ok(()) => log::info!("bildirim sesi {} sessize alındı", duration.as_query()),
        Err(e) => log::warn!("sessize alma kaydedilemedi: {e}"),
    }
    navigate(
        app,
        Navigate {
            route: Route::Settings,
            section: Some(SECTION_NOTIFICATIONS.to_owned()),
        },
    );
    status::publish(app).await;
}

/// Shows the window and tells the UI where to go. Before the UI is ready
/// (cold start) the request is kept in `pending_nav` for `ui_ready`, and
/// the window is shown once the UI has rendered.
pub fn navigate(app: &AppHandle, nav: Navigate) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    {
        // Same lock as `ui_ready`, so the flag and the slot change together.
        let mut pending = lock(&state.pending_nav);
        if !state.ui_ready.load(Ordering::SeqCst) {
            *pending = Some(nav);
            state.show_on_ready.store(true, Ordering::SeqCst);
            return;
        }
    }
    window::show_and_focus(app);
    if let Err(e) = nav.emit(app) {
        log::warn!("gezinme olayı gönderilemedi: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deeplink_section_updates() {
        assert_eq!(
            section_for(Route::Settings, Some("updates")),
            Some("updates".to_owned())
        );
    }

    #[test]
    fn deeplink_section_default() {
        assert_eq!(
            section_for(Route::Settings, Some("system")),
            Some("notifications".to_owned())
        );
        assert_eq!(
            section_for(Route::Settings, None),
            Some("notifications".to_owned())
        );
    }

    #[test]
    fn deeplink_section_non_settings() {
        assert_eq!(section_for(Route::Status, Some("updates")), None);
        assert_eq!(section_for(Route::Home, None), None);
    }
}
