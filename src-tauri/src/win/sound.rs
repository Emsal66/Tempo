//! Strategy B sound playback (D-09/D-10): a silent toast plus the app
//! playing the Mornfold WAV itself.
//!
//! The shell plays only when Windows allows notifications for the app and
//! `SHQueryUserNotificationState` says the user accepts them (no Do Not
//! Disturb, presentation mode or full-screen app). The mapping from Focus
//! Assist / DND to that state is unverified (RESEARCH A3), so the user's
//! own sound switch in Settings stays authoritative (T-01-14-05).

#![cfg(windows)]

use std::os::windows::ffi::OsStrExt as _;
use std::path::Path;

use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
use windows::Win32::UI::Shell::{QUNS_ACCEPTS_NOTIFICATIONS, SHQueryUserNotificationState};
use windows::core::PCWSTR;

/// Whether the user currently accepts notifications (not busy, not in
/// presentation mode, not in quiet time). Errors count as "no".
pub fn windows_accepts_notifications() -> bool {
    // SAFETY: takes no pointers; returns the state by value.
    let state = unsafe { SHQueryUserNotificationState() };
    state.is_ok_and(|s| s == QUNS_ACCEPTS_NOTIFICATIONS)
}

/// Plays the WAV at `path` asynchronously. `SND_NODEFAULT`: a missing or
/// unreadable file stays silent instead of playing the system default
/// beep. Failures are logged, never fatal.
pub fn play(path: &Path) {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is NUL-terminated and outlives the call; with
    // SND_FILENAME | SND_ASYNC, PlaySound copies the name before returning.
    let ok = unsafe {
        PlaySoundW(
            PCWSTR(wide.as_ptr()),
            None,
            SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
        )
    };
    if !ok.as_bool() {
        log::warn!("bildirim sesi çalınamadı");
    }
}
