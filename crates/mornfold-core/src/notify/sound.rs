//! Notification sound settings and policy (D-09/D-10).
//!
//! Two strategies, because custom toast audio for unpackaged apps is
//! unverified on Windows 11:
//! - A ([`SoundStrategy::ToastAudio`]): `<audio src="file:///…wav"/>` in the
//!   toast itself;
//! - B ([`SoundStrategy::AppPlayback`]): a silent toast, and the app plays
//!   the WAV.
//!
//! [`decide`] is pure; the shell only acts on the returned [`SoundPlan`].

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::deeplink::MuteDuration;
use super::spec::ToastAudio;
use crate::error::CoreError;
use crate::settings;

/// Notification sources that have their own sound toggle in Settings.
pub const KNOWN_SOURCES: &[&str] = &["system", "updates"];

/// How the Mornfold sound is played.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SoundStrategy {
    /// Strategy A: custom `<audio src>` in the toast XML.
    #[default]
    ToastAudio,
    /// Strategy B: silent toast, the app plays the WAV.
    AppPlayback,
}

/// Persisted sound settings (`settings::KEY_SOUND`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct SoundSettings {
    /// Global sound switch.
    pub enabled: bool,
    pub strategy: SoundStrategy,
    /// Per-source switch; a missing source plays.
    pub per_source: BTreeMap<String, bool>,
    /// Sounds are muted while `now < muted_until_ms`.
    pub muted_until_ms: Option<i64>,
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            strategy: SoundStrategy::ToastAudio,
            per_source: BTreeMap::new(),
            muted_until_ms: None,
        }
    }
}

/// What to do about sound for one toast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundPlan {
    pub toast_audio: ToastAudio,
    /// Strategy B: the app should play the WAV itself (the shell still
    /// checks the OS notification state before playing).
    pub app_should_play: bool,
}

/// Decides the toast audio and whether the app plays the sound. Never
/// returns custom audio when sound is off, the source is off or muted.
pub fn decide(settings: &SoundSettings, source: &str, now_ms: i64, wav_uri: &str) -> SoundPlan {
    let source_on = settings.per_source.get(source).copied().unwrap_or(true);
    let muted = settings.muted_until_ms.is_some_and(|until| now_ms < until);

    if !settings.enabled || !source_on || muted {
        return SoundPlan {
            toast_audio: ToastAudio::Silent,
            app_should_play: false,
        };
    }
    match settings.strategy {
        SoundStrategy::ToastAudio => SoundPlan {
            toast_audio: ToastAudio::Custom {
                uri: wav_uri.to_owned(),
            },
            app_should_play: false,
        },
        SoundStrategy::AppPlayback => SoundPlan {
            toast_audio: ToastAudio::Silent,
            app_should_play: true,
        },
    }
}

/// Returns settings muted for `duration` from `now_ms`. An existing longer
/// mute is kept.
pub fn apply_mute(settings: &SoundSettings, duration: MuteDuration, now_ms: i64) -> SoundSettings {
    let until = now_ms.saturating_add(duration.as_ms());
    let muted_until_ms = Some(settings.muted_until_ms.map_or(until, |old| old.max(until)));
    SoundSettings {
        muted_until_ms,
        ..settings.clone()
    }
}

/// Loads sound settings. Absent or unreadable values fall back to the
/// defaults, so a bad settings row never blocks notifications.
pub async fn load(pool: &SqlitePool) -> Result<SoundSettings, CoreError> {
    match settings::get::<SoundSettings>(pool, settings::KEY_SOUND).await {
        Ok(value) => Ok(value.unwrap_or_default()),
        Err(CoreError::Serde(e)) => {
            tracing::warn!(error = %e, "unreadable sound settings, using defaults");
            Ok(SoundSettings::default())
        }
        Err(e) => Err(e),
    }
}

/// Persists sound settings.
pub async fn save(pool: &SqlitePool, s: &SoundSettings, now_ms: i64) -> Result<(), CoreError> {
    settings::set(pool, settings::KEY_SOUND, s, now_ms).await
}

/// Converts a Windows path to a `file:` URI for `<audio src>`.
///
/// Backslashes become `/`, the drive colon is kept, and every byte outside
/// `A-Za-z0-9-._~` (UTF-8, uppercase hex) is percent-encoded. The `\\?\`
/// extended-length prefix is dropped and UNC paths become
/// `file://server/share/…`.
///
/// `C:\Users\Ömer Ş\x.wav` → `file:///C:/Users/%C3%96mer%20%C5%9E/x.wav`
pub fn file_uri(windows_path: &str) -> String {
    let path = windows_path.replace('\\', "/");
    let (prefix, rest) = if let Some(unc) = path.strip_prefix("//?/UNC/") {
        ("file://", unc)
    } else if let Some(local) = path.strip_prefix("//?/") {
        ("file:///", local)
    } else if let Some(unc) = path.strip_prefix("//") {
        ("file://", unc)
    } else {
        ("file:///", path.trim_start_matches('/'))
    };

    let bytes = rest.as_bytes();
    let has_drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';

    let mut out = String::with_capacity(prefix.len() + rest.len() * 3);
    out.push_str(prefix);
    for (i, &b) in bytes.iter().enumerate() {
        let keep = b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/')
            || (i == 1 && has_drive);
        if keep {
            out.push(char::from(b));
        } else {
            // Writing to a String cannot fail.
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}
