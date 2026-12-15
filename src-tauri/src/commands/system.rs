//! System commands: app info, UI-ready handshake, autostart, log folder.
//!
//! The webview has no plugin permissions (capabilities/main.json), so
//! autostart and the opener are reachable only through these narrow commands.

use std::sync::atomic::Ordering;

use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_opener::OpenerExt as _;

use crate::error::AppError;
use crate::events::Navigate;
use crate::state::{AppState, lock};
use crate::window;

/// Static facts about the running build.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    /// App version (from `src-tauri/Cargo.toml`, ADR 0001).
    pub version: String,
    /// Bundle identifier (`com.mornfold.desktop`).
    pub identifier: String,
    /// True for debug builds.
    pub debug: bool,
}

/// Returns the app version, identifier and build flavour.
#[tauri::command]
#[specta::specta]
pub fn app_info(app: AppHandle) -> AppInfo {
    AppInfo {
        version: app.package_info().version.to_string(),
        identifier: app.config().identifier.clone(),
        debug: cfg!(debug_assertions),
    }
}

/// Called by the UI once its first frame is rendered. Reveals the window
/// exactly once, unless the app was started `--minimized` (D-07), and
/// returns (and clears) a navigation requested by a toast before the UI
/// was ready (cold start from a toast click).
#[tauri::command]
#[specta::specta]
pub fn ui_ready(app: AppHandle, state: State<'_, AppState>) -> Result<Option<Navigate>, AppError> {
    let pending = {
        // Same lock as `deeplink::navigate`: a request is either stored
        // before the flag flips (and returned here) or emitted after it.
        let mut slot = lock(&state.pending_nav);
        state.ui_ready.store(true, Ordering::SeqCst);
        slot.take()
    };
    if state.show_on_ready.swap(false, Ordering::SeqCst) {
        window::show_and_focus(&app);
    }
    Ok(pending)
}

/// Whether Mornfold starts at Windows sign-in.
#[tauri::command]
#[specta::specta]
pub fn autostart_get(app: AppHandle) -> Result<bool, AppError> {
    app.autolaunch()
        .is_enabled()
        .map_err(|e| AppError::Platform(format!("otomatik başlatma okunamadı: {e}")))
}

/// Turns start-at-sign-in on or off (registered with `--minimized`) and
/// returns the resulting state as read back from the OS.
#[tauri::command]
#[specta::specta]
pub fn autostart_set(app: AppHandle, enabled: bool) -> Result<bool, AppError> {
    let manager = app.autolaunch();
    let result = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    result.map_err(|e| AppError::Platform(format!("otomatik başlatma değiştirilemedi: {e}")))?;
    let now = manager
        .is_enabled()
        .map_err(|e| AppError::Platform(format!("otomatik başlatma okunamadı: {e}")))?;
    log::info!("otomatik başlatma: {now}");
    Ok(now)
}

/// Opens the local log folder in the system file manager.
#[tauri::command]
#[specta::specta]
pub fn open_log_dir(app: AppHandle) -> Result<(), AppError> {
    let dir = app
        .path()
        .app_log_dir()
        .map_err(|e| AppError::Platform(format!("log klasörü bulunamadı: {e}")))?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| AppError::Platform(format!("log klasörü oluşturulamadı: {e}")))?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| AppError::Platform(format!("log klasörü açılamadı: {e}")))
}
