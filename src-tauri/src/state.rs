//! Shell state managed by Tauri (`app.manage(AppState { .. })`).
//!
//! Later shell plans (01-12 vault, 01-13 tray, 01-14 toasts, 01-16 updater)
//! extend this struct; the fields below are a stable contract.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64};

use mornfold_core::clock::Clock;
use mornfold_core::startup::StartupArgs;

/// Process-wide shell state.
pub struct AppState {
    /// The app database (WAL, migrated at startup).
    pub pool: sqlx::SqlitePool,
    /// Wall clock shared with core services.
    pub clock: Arc<dyn Clock>,
    /// How this process was launched (`--minimized`, cold-start deep link).
    pub startup: StartupArgs,
    /// Set once the UI has rendered and called the `ui_ready` command.
    pub ui_ready: AtomicBool,
    /// Whether `ui_ready` should reveal the window (false for `--minimized`).
    /// Swapped to false the first time it is consumed.
    pub show_on_ready: AtomicBool,
    /// Wall-clock ms of the last main-window blur (tray toggle rule).
    pub last_blur_ms: AtomicI64,
}

impl AppState {
    /// Builds the initial state for a freshly started process.
    pub fn new(pool: sqlx::SqlitePool, clock: Arc<dyn Clock>, startup: StartupArgs) -> Self {
        let show = !startup.minimized;
        AppState {
            pool,
            clock,
            startup,
            ui_ready: AtomicBool::new(false),
            show_on_ready: AtomicBool::new(show),
            last_blur_ms: AtomicI64::new(0),
        }
    }
}
