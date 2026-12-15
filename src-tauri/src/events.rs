//! Typed events pushed from the shell to the UI (registered in `ipc::builder`).

use mornfold_core::notify::Route;
use mornfold_core::state::StatusSnapshot;
use serde::{Deserialize, Serialize};

/// A fresh status snapshot after every scheduler tick, pause change and the
/// 60-second refresh. The UI writes it straight into the `status` query.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct StatusChanged(pub StatusSnapshot);

/// Asks the UI to open a route (and optionally a Settings section, e.g.
/// `"notifications"` or `"updates"`) after a toast or `mornfold://` link
/// was activated. On a cold start it is returned by `ui_ready` instead.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, tauri_specta::Event,
)]
pub struct Navigate {
    pub route: Route,
    pub section: Option<String>,
}
