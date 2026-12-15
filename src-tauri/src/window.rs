//! Main window lifecycle helpers (show/hide/toggle).
//!
//! The window is created hidden (`visible: false` in tauri.conf.json) and is
//! only revealed here: after the UI signals ready, on a second launch, from
//! the tray, or by the 3-second fallback in `setup`. Closing hides it (D-14).

use std::sync::atomic::Ordering;

use tauri::{AppHandle, Manager};

use crate::notifier;
use crate::state::AppState;

/// Label of the main window (matches tauri.conf.json).
pub const MAIN: &str = "main";

/// A blur this recent (ms) still counts as "the window was focused" when the
/// tray icon is clicked, because the click itself steals focus first.
const TOGGLE_BLUR_GRACE_MS: i64 = 300;

/// Brings the main window to the front: unminimize → show → focus.
///
/// Order matters on Windows (Pitfall 6): a minimized window must be restored
/// before it can take focus. Windows' foreground-lock rules may still turn
/// `set_focus` into a taskbar flash when the process has not received input.
/// If smoke test S-5 shows that, apply the documented workaround here:
/// `set_always_on_top(true)` → `set_focus()` → `set_always_on_top(false)`.
pub fn show_and_focus(app: &AppHandle) {
    let Some(window) = app.get_webview_window(MAIN) else {
        log::warn!("ana pencere bulunamadı");
        return;
    };
    if let Err(e) = window.unminimize() {
        log::warn!("pencere geri yüklenemedi: {e}");
    }
    if let Err(e) = window.show() {
        log::warn!("pencere gösterilemedi: {e}");
    }
    if let Err(e) = window.set_focus() {
        log::warn!("pencere odaklanamadı: {e}");
    }
    // Showing the window counts as having seen the notifications (D-12):
    // the tray unread dot clears. Called from sync callbacks, so only spawn.
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = notifier::mark_all_read_and_publish(handle).await {
            log::warn!("bildirimler okundu işaretlenemedi: {e}");
        }
    });
}

/// Hides the main window without any notification (D-14).
pub fn hide(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN)
        && let Err(e) = window.hide()
    {
        log::warn!("pencere gizlenemedi: {e}");
    }
}

/// Tray left-click behaviour (RESEARCH Pattern 3, wired by plan 01-13).
///
/// Hides the window when it is visible and either focused or blurred less
/// than 300 ms ago (the tray click itself blurs it); otherwise shows it.
pub fn toggle(app: &AppHandle) {
    let Some(window) = app.get_webview_window(MAIN) else {
        return;
    };
    let visible = window.is_visible().unwrap_or(false);
    let minimized = window.is_minimized().unwrap_or(false);
    let focused = window.is_focused().unwrap_or(false);
    let recently_blurred = app.try_state::<AppState>().is_some_and(|state| {
        let last = state.last_blur_ms.load(Ordering::SeqCst);
        last > 0 && state.clock.now_ms().saturating_sub(last) < TOGGLE_BLUR_GRACE_MS
    });

    if should_hide(visible, minimized, focused, recently_blurred) {
        hide(app);
    } else {
        show_and_focus(app);
    }
}

/// Pure toggle decision, kept separate so the rule is easy to read and test.
fn should_hide(visible: bool, minimized: bool, focused: bool, recently_blurred: bool) -> bool {
    visible && !minimized && (focused || recently_blurred)
}

#[cfg(test)]
mod tests {
    use super::should_hide;

    #[test]
    fn toggle_rule() {
        // Visible and focused (or just blurred by the tray click) → hide.
        assert!(should_hide(true, false, true, false));
        assert!(should_hide(true, false, false, true));
        // Visible but in the background for a while → bring to front.
        assert!(!should_hide(true, false, false, false));
        // Hidden or minimized → show.
        assert!(!should_hide(false, false, false, true));
        assert!(!should_hide(true, true, true, true));
    }
}
