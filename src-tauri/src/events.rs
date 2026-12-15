//! Typed events pushed from the shell to the UI (registered in `ipc::builder`).

use mornfold_core::state::StatusSnapshot;
use serde::{Deserialize, Serialize};

/// A fresh status snapshot after every scheduler tick, pause change and the
/// 60-second refresh. The UI writes it straight into the `status` query.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct StatusChanged(pub StatusSnapshot);
