//! The single error type every IPC command returns.
//!
//! Serialized as `{ "kind": "...", "message": "..." }` so the UI can switch on
//! `kind`. Messages are human-readable (Turkish where they surface in the UI)
//! and must never contain secret values: callers pass only descriptions,
//! never key material or plaintext.

use mornfold_core::CoreError;

/// Errors returned by Mornfold's typed commands.
#[derive(Debug, thiserror::Error, serde::Serialize, specta::Type)]
#[serde(tag = "kind", content = "message")]
pub enum AppError {
    /// A failure inside `mornfold-core` (DB, settings, scheduler...).
    #[error("{0}")]
    Core(String),
    /// Vault / Credential Manager failures (plan 01-12).
    #[error("{0}")]
    Vault(String),
    /// Toast / notification failures (plan 01-14).
    #[error("{0}")]
    Notify(String),
    /// Updater failures (plan 01-16).
    #[error("{0}")]
    Update(String),
    /// OS integration failures (autostart, opener, window, paths).
    #[error("{0}")]
    Platform(String),
    /// Invalid input from the UI.
    #[error("{0}")]
    Invalid(String),
    /// The requested item does not exist.
    #[error("bulunamadı")]
    NotFound,
    /// An update install was requested but no verified update is ready.
    #[error("hazır güncelleme yok")]
    UpdateNotReady,
}

impl From<CoreError> for AppError {
    fn from(err: CoreError) -> Self {
        match err {
            CoreError::Invalid(msg) => AppError::Invalid(msg),
            other => AppError::Core(other.to_string()),
        }
    }
}

impl From<tauri::Error> for AppError {
    fn from(err: tauri::Error) -> Self {
        AppError::Platform(err.to_string())
    }
}
