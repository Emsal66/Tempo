//! Secrets and vault commands (plan 01-12, SHELL-07, D-15..D-18).
//!
//! SHELL-07 RULE: this IPC surface is write-only. No command here (or
//! anywhere in the shell) may call `Vault::get_for_connector` or return a
//! secret value; the UI only ever receives `SecretMeta` (masked hint),
//! `SecretTestResult` or `VaultStatus`. `secrets_test_saved` is the only
//! command that causes a stored value to be decrypted, and that happens
//! inside core (`Vault::test_saved`), which returns only the test result.
//! `ui/src/test/bindings.contract.test.ts` enforces this on the generated
//! bindings.
//!
//! Incoming values are moved into a `SecretString` immediately (no clones,
//! no trimming here: core trims). Only names, ids and result kinds are
//! logged, never values.

use mornfold_core::state::VaultStatus;
use mornfold_core::vault::{SecretMeta, SecretTestResult, VaultError};
use secrecy::SecretString;
use tauri::State;

use crate::error::AppError;
use crate::state::AppState;

fn vault_err(err: VaultError) -> AppError {
    match err {
        VaultError::NotFound => AppError::NotFound,
        // Display never includes a value (VaultError carries none).
        other => AppError::Vault(other.to_string()),
    }
}

/// Short, value-free name of a test outcome for logs.
fn result_kind(result: &SecretTestResult) -> &'static str {
    match result {
        SecretTestResult::NotTestable => "NotTestable",
        SecretTestResult::Valid { .. } => "Valid",
        SecretTestResult::Invalid { .. } => "Invalid",
        SecretTestResult::Unreachable { .. } => "Unreachable",
    }
}

/// Lists stored secrets as metadata only (name + masked hint).
#[tauri::command]
#[specta::specta]
pub async fn secrets_list(state: State<'_, AppState>) -> Result<Vec<SecretMeta>, AppError> {
    state.vault.list().await.map_err(vault_err)
}

/// Stores (or replaces, by name) a secret and returns its metadata.
#[tauri::command]
#[specta::specta]
pub async fn secrets_set(
    state: State<'_, AppState>,
    name: String,
    value: String,
) -> Result<SecretMeta, AppError> {
    let value = SecretString::from(value);
    let meta = state.vault.set(&name, value).await.map_err(vault_err)?;
    log::info!("anahtar kaydedildi: id={} ad={}", meta.id, meta.name);
    Ok(meta)
}

/// Deletes a secret by id (D-16: no extra verification).
#[tauri::command]
#[specta::specta]
pub async fn secrets_delete(state: State<'_, AppState>, id: String) -> Result<(), AppError> {
    state.vault.delete(&id).await.map_err(vault_err)?;
    log::info!("anahtar silindi: id={id}");
    Ok(())
}

/// Tests an entered (unsaved) key against its provider in core (D-17).
#[tauri::command]
#[specta::specta]
pub async fn secrets_test(
    state: State<'_, AppState>,
    value: String,
) -> Result<SecretTestResult, AppError> {
    let secret = SecretString::from(value);
    let result = state.tester.test(&secret).await;
    drop(secret);
    log::info!("anahtar testi: {}", result_kind(&result));
    Ok(result)
}

/// Tests a saved key in core and returns only the result (D-17 "Test et").
#[tauri::command]
#[specta::specta]
pub async fn secrets_test_saved(
    state: State<'_, AppState>,
    id: String,
) -> Result<SecretTestResult, AppError> {
    let result = state
        .vault
        .test_saved(&id, &state.tester)
        .await
        .map_err(vault_err)?;
    log::info!("kayıtlı anahtar testi: id={id} {}", result_kind(&result));
    Ok(result)
}

/// Current vault status (Unlocked / KeyLost / KeyMismatch / Unavailable).
#[tauri::command]
#[specta::specta]
pub fn vault_status(state: State<'_, AppState>) -> Result<VaultStatus, AppError> {
    Ok(state.vault.status())
}

/// Wipes every secret and creates a new master key. The UI calls this only
/// after the user confirmed "Kasayı sıfırla".
#[tauri::command]
#[specta::specta]
pub async fn vault_reset(state: State<'_, AppState>) -> Result<VaultStatus, AppError> {
    log::warn!("kasa sıfırlama istendi");
    state.vault.reset().await.map_err(vault_err)?;
    Ok(state.vault.status())
}
