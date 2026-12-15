//! Status and pause commands for the Durum page (D-06, D-13).

use mornfold_core::pause;
use mornfold_core::state::{PauseChoice, StatusSnapshot};
use tauri::{AppHandle, State};

use crate::error::AppError;
use crate::state::AppState;
use crate::status;

/// The current status snapshot (health, last check, pause, runs...).
#[tauri::command]
#[specta::specta]
pub async fn status_get(app: AppHandle) -> Result<StatusSnapshot, AppError> {
    status::build_snapshot(&app).await
}

/// Pauses all pausable background checks ("Tümünü duraklat") and returns
/// the new snapshot.
#[tauri::command]
#[specta::specta]
pub async fn pause_set(
    app: AppHandle,
    state: State<'_, AppState>,
    choice: PauseChoice,
) -> Result<StatusSnapshot, AppError> {
    pause::set(&state.pool, choice, state.clock.as_ref()).await?;
    log::info!("tümü duraklatıldı: {choice:?}");
    let _ = state.kick_tx.send(());
    snapshot_and_announce(&app).await
}

/// Ends the pause ("Devam et"); a kick runs overdue pausable jobs once.
#[tauri::command]
#[specta::specta]
pub async fn pause_resume(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<StatusSnapshot, AppError> {
    pause::clear(&state.pool).await?;
    log::info!("duraklatma kaldırıldı");
    let _ = state.kick_tx.send(());
    snapshot_and_announce(&app).await
}

async fn snapshot_and_announce(app: &AppHandle) -> Result<StatusSnapshot, AppError> {
    let snap = status::build_snapshot(app).await?;
    status::announce(app, &snap).await;
    Ok(snap)
}
