//! Vault: envelope encryption of secrets (SHELL-07, D-15..D-18).
//!
//! Secret values are stored only as AES-256-GCM ciphertext in SQLite under a
//! 32-byte master key held by a [`KeyProvider`] (Credential Manager on
//! Windows). A key check value (KCV) in `vault_meta` tells on startup
//! whether the provider's key matches the stored data; the vault never
//! silently generates a new key over existing ciphertext.
//!
//! The UI-facing API is write-only: `list`, `set`, `delete`, `reset` (and
//! `test_saved`, which returns only a test result). The single plaintext
//! read path, [`Vault::get_for_connector`], is core-internal.
//!
//! Plaintext only ever lives in `SecretString` / `Zeroizing` buffers. Logs
//! carry secret ids and names, never values.

mod crypto;
mod providers;
mod store;
mod testers;

use std::sync::Arc;

use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::clock::Clock;
use crate::error::CoreError;
use crate::masking;
use crate::platform::{KeyProvider, KeyProviderError, MasterKey};
use crate::state::VaultStatus;

#[cfg(not(windows))]
pub use providers::FileKeyProvider;
pub use providers::{KEYRING_SERVICE, KEYRING_USER, KeyringKeyProvider, MemKeyProvider};
pub use testers::{
    KnownProvider, ProviderEndpoints, ProviderTester, SecretTestResult, TEST_TIMEOUT,
    detect_provider,
};

/// Maximum secret name length in characters.
pub const MAX_NAME_CHARS: usize = 64;
/// Maximum secret value length in bytes (after trimming).
pub const MAX_VALUE_BYTES: usize = 8192;

/// Non-secret metadata of a stored secret (what the UI may see).
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SecretMeta {
    pub id: String,
    pub name: String,
    pub masked_hint: String,
    pub updated_at_ms: i64,
}

impl From<store::ListRow> for SecretMeta {
    fn from(r: store::ListRow) -> Self {
        SecretMeta {
            id: r.id,
            name: r.name,
            masked_hint: r.masked_hint,
            updated_at_ms: r.updated_at,
        }
    }
}

/// Vault errors. No variant ever carries a secret value.
#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("kasa kilitli: {0:?}")]
    Locked(VaultStatus),
    #[error("anahtar bulunamadı")]
    NotFound,
    #[error("geçersiz ad")]
    InvalidName,
    #[error("geçersiz değer")]
    InvalidValue,
    #[error("şifreleme hatası")]
    Crypto,
    #[error("anahtar sağlayıcı hatası: {0}")]
    Provider(KeyProviderError),
    #[error(transparent)]
    Core(#[from] CoreError),
}

impl From<crypto::CryptoError> for VaultError {
    fn from(_: crypto::CryptoError) -> Self {
        VaultError::Crypto
    }
}

impl From<sqlx::Error> for VaultError {
    fn from(e: sqlx::Error) -> Self {
        VaultError::Core(CoreError::Db(e))
    }
}

/// The secret vault. Cheap to share behind an `Arc`.
pub struct Vault {
    pool: SqlitePool,
    provider: Arc<dyn KeyProvider>,
    clock: Arc<dyn Clock>,
    /// The unlocked master key; `None` unless status is `Unlocked`. The write
    /// lock also serializes `set` and `reset`.
    key: tokio::sync::RwLock<Option<MasterKey>>,
    status: std::sync::RwLock<VaultStatus>,
}

impl Vault {
    /// Opens the vault. Never fails: [`Vault::status`] reports the outcome.
    ///
    /// State machine:
    /// - provider error → `Unavailable`
    /// - key + KCV opens → `Unlocked`
    /// - key + no KCV + no secrets → write KCV → `Unlocked`
    /// - key + KCV fails → `KeyMismatch`
    /// - no key + (KCV or secrets) → `KeyLost` (never regenerates)
    /// - no key + empty → generate, store, write KCV → `Unlocked`
    pub async fn open(
        pool: SqlitePool,
        provider: Arc<dyn KeyProvider>,
        clock: Arc<dyn Clock>,
    ) -> Vault {
        let (status, key) = initialise(&pool, provider.as_ref(), clock.as_ref()).await;
        tracing::info!(status = ?status, "kasa açıldı");
        Vault {
            pool,
            provider,
            clock,
            key: tokio::sync::RwLock::new(key),
            status: std::sync::RwLock::new(status),
        }
    }

    /// Current vault status.
    pub fn status(&self) -> VaultStatus {
        *self
            .status
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn set_status(&self, s: VaultStatus) {
        *self
            .status
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = s;
    }

    fn require_unlocked(&self) -> Result<(), VaultError> {
        match self.status() {
            VaultStatus::Unlocked => Ok(()),
            other => Err(VaultError::Locked(other)),
        }
    }

    /// Lists secret metadata. Works in every status (metadata is not secret).
    pub async fn list(&self) -> Result<Vec<SecretMeta>, VaultError> {
        Ok(store::list(&self.pool)
            .await?
            .into_iter()
            .map(SecretMeta::from)
            .collect())
    }

    /// Stores (or replaces, by name) a secret. Requires `Unlocked`.
    ///
    /// The value is trimmed of leading/trailing whitespace first (pasted keys
    /// often carry a trailing newline); the masked hint is computed here.
    pub async fn set(&self, name: &str, value: SecretString) -> Result<SecretMeta, VaultError> {
        let value = SecretString::from(value.expose_secret().trim());
        let name = validate_name(name)?;
        let plain = value.expose_secret();
        if plain.is_empty() || plain.len() > MAX_VALUE_BYTES {
            return Err(VaultError::InvalidValue);
        }

        let guard = self.key.write().await;
        self.require_unlocked()?;
        let key = guard.as_ref().ok_or(VaultError::Locked(self.status()))?;

        let masked_hint = masking::mask(plain);
        let now_ms = self.clock.now_ms();
        let existing = store::find_id_by_name(&self.pool, name).await?;
        let is_new = existing.is_none();
        let id = existing.unwrap_or_else(|| ulid::Ulid::generate().to_string());

        let sealed = crypto::seal(
            key,
            plain.as_bytes(),
            &crypto::secret_aad(&id, crypto::KEY_VERSION),
        )?;
        drop(value);

        let write = store::SecretWrite {
            id: &id,
            name,
            ciphertext: &sealed.ciphertext,
            nonce: &sealed.nonce,
            key_version: crypto::KEY_VERSION,
            masked_hint: &masked_hint,
            now_ms,
        };
        if is_new {
            store::insert_secret(&self.pool, &write).await?;
        } else {
            store::update_secret(&self.pool, &write).await?;
        }
        drop(guard);

        tracing::debug!(id = %id, name = %name, new = is_new, "kasa kaydı yazıldı");
        let row = store::get_list_row(&self.pool, &id)
            .await?
            .ok_or(VaultError::NotFound)?;
        Ok(SecretMeta::from(row))
    }

    /// Deletes a secret by id. Works in every status.
    pub async fn delete(&self, id: &str) -> Result<(), VaultError> {
        if store::delete_secret(&self.pool, id).await? {
            tracing::debug!(id = %id, "kasa kaydı silindi");
            Ok(())
        } else {
            Err(VaultError::NotFound)
        }
    }

    /// Returns a secret's plaintext for a connector.
    ///
    /// Core-internal. MUST NOT be exposed through any Tauri command
    /// (SHELL-07). The UI never reads a secret back.
    pub async fn get_for_connector(&self, name: &str) -> Result<SecretString, VaultError> {
        self.require_unlocked()?;
        let row = store::find_by_name(&self.pool, name)
            .await?
            .ok_or(VaultError::NotFound)?;
        self.decrypt_row(&row).await
    }

    /// Re-tests a saved key against its provider (D-17 "Test et").
    ///
    /// Decrypts inside core, runs the test, drops the plaintext and returns
    /// ONLY the [`SecretTestResult`]; the value never leaves core.
    pub async fn test_saved(
        &self,
        id: &str,
        tester: &ProviderTester,
    ) -> Result<SecretTestResult, VaultError> {
        self.require_unlocked()?;
        let row = store::find_by_id(&self.pool, id)
            .await?
            .ok_or(VaultError::NotFound)?;
        let value = self.decrypt_row(&row).await?;
        let result = tester.test(&value).await;
        drop(value);
        tracing::debug!(id = %row.id, name = %row.name, "kayıtlı anahtar test edildi");
        Ok(result)
    }

    /// Wipes every secret, the KCV and the provider's key, then generates a
    /// fresh key. Only called after explicit user confirmation (KeyLost /
    /// KeyMismatch recovery). Ends `Unlocked` on success.
    pub async fn reset(&self) -> Result<(), VaultError> {
        let mut guard = self.key.write().await;
        *guard = None;
        store::delete_all(&self.pool).await?;
        self.provider.delete().map_err(|e| {
            self.set_status(VaultStatus::Unavailable);
            VaultError::Provider(e)
        })?;

        let key = MasterKey::generate();
        if let Err(e) = self.provider.store(&key) {
            self.set_status(VaultStatus::Unavailable);
            return Err(VaultError::Provider(e));
        }
        let sealed = crypto::seal_kcv(&key)?;
        store::insert_meta(
            &self.pool,
            crypto::KEY_VERSION,
            &sealed.ciphertext,
            &sealed.nonce,
            self.clock.now_ms(),
        )
        .await?;
        *guard = Some(key);
        self.set_status(VaultStatus::Unlocked);
        tracing::warn!("kasa sıfırlandı; tüm kayıtlı anahtarlar silindi");
        Ok(())
    }

    /// Decrypts one row with the unlocked key. Shared by
    /// `get_for_connector` and `test_saved`.
    async fn decrypt_row(&self, row: &store::CipherRow) -> Result<SecretString, VaultError> {
        let guard = self.key.read().await;
        let key = guard.as_ref().ok_or(VaultError::Locked(self.status()))?;
        let plain = crypto::open(
            key,
            &row.ciphertext,
            &row.nonce,
            &crypto::secret_aad(&row.id, row.key_version),
        )
        .inspect_err(|_| {
            tracing::warn!(id = %row.id, name = %row.name, "kasa kaydı çözülemedi (doğrulama başarısız)");
        })?;
        let text = std::str::from_utf8(&plain).map_err(|_| VaultError::Crypto)?;
        Ok(SecretString::from(text))
    }
}

/// Validates and trims a secret name.
fn validate_name(name: &str) -> Result<&str, VaultError> {
    let name = name.trim();
    let chars = name.chars().count();
    if chars == 0 || chars > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(VaultError::InvalidName);
    }
    Ok(name)
}

/// The open-time state machine (see [`Vault::open`]).
async fn initialise(
    pool: &SqlitePool,
    provider: &dyn KeyProvider,
    clock: &dyn Clock,
) -> (VaultStatus, Option<MasterKey>) {
    let loaded = match provider.load() {
        Ok(k) => k,
        Err(e) => {
            tracing::warn!(error = %e, "kasa anahtar sağlayıcısına ulaşılamadı");
            return (VaultStatus::Unavailable, None);
        }
    };
    match decide(pool, provider, clock, loaded).await {
        Ok(outcome) => outcome,
        Err(e) => {
            tracing::warn!(error = %e, "kasa durumu belirlenemedi");
            (VaultStatus::Unavailable, None)
        }
    }
}

async fn decide(
    pool: &SqlitePool,
    provider: &dyn KeyProvider,
    clock: &dyn Clock,
    loaded: Option<MasterKey>,
) -> Result<(VaultStatus, Option<MasterKey>), VaultError> {
    let meta = store::get_meta(pool, crypto::KEY_VERSION).await?;
    let has_any_meta = meta.is_some() || store::any_meta(pool).await?;
    let secrets = store::count_secrets(pool).await?;

    match (loaded, meta) {
        (Some(key), Some(meta)) => {
            if crypto::kcv_matches(&key, &meta.kcv, &meta.kcv_nonce) {
                Ok((VaultStatus::Unlocked, Some(key)))
            } else {
                Ok((VaultStatus::KeyMismatch, None))
            }
        }
        (Some(key), None) => {
            if has_any_meta {
                // A KCV for another key version exists: not ours.
                return Ok((VaultStatus::KeyMismatch, None));
            }
            if secrets > 0 {
                // KCV row missing but secrets exist: accept the key only if
                // it really opens the stored data.
                let opens = match store::first_secret(pool).await? {
                    Some(row) => crypto::open(
                        &key,
                        &row.ciphertext,
                        &row.nonce,
                        &crypto::secret_aad(&row.id, row.key_version),
                    )
                    .is_ok(),
                    None => true,
                };
                if !opens {
                    return Ok((VaultStatus::KeyMismatch, None));
                }
            }
            write_kcv(pool, clock, &key).await?;
            Ok((VaultStatus::Unlocked, Some(key)))
        }
        (None, _) if has_any_meta || secrets > 0 => {
            tracing::warn!(
                "kasa anahtarı bulunamadı; kayıtlı veriler varken yeni anahtar üretilmiyor"
            );
            Ok((VaultStatus::KeyLost, None))
        }
        (None, _) => {
            // Fresh install: store the key first, then the KCV, so a crash
            // in between never leaves a KCV without a key (= KeyLost).
            let key = MasterKey::generate();
            if let Err(e) = provider.store(&key) {
                tracing::warn!(error = %e, "yeni kasa anahtarı saklanamadı");
                return Ok((VaultStatus::Unavailable, None));
            }
            write_kcv(pool, clock, &key).await?;
            tracing::info!("yeni kasa anahtarı oluşturuldu");
            Ok((VaultStatus::Unlocked, Some(key)))
        }
    }
}

async fn write_kcv(
    pool: &SqlitePool,
    clock: &dyn Clock,
    key: &MasterKey,
) -> Result<(), VaultError> {
    let sealed = crypto::seal_kcv(key)?;
    store::insert_meta(
        pool,
        crypto::KEY_VERSION,
        &sealed.ciphertext,
        &sealed.nonce,
        clock.now_ms(),
    )
    .await?;
    Ok(())
}
