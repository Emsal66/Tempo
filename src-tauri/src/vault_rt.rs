//! Vault runtime wiring (plan 01-12, D-18, SHELL-07).
//!
//! Chooses the master key store and opens the core [`Vault`]:
//! - Windows: `windows_native_keyring_store` becomes keyring-core's default
//!   store and the key lives in Credential Manager as the generic credential
//!   `vault-master-key-v1.Mornfold` with `persistence=Local`, so it never
//!   roams with a domain profile (Pitfall 13).
//! - Elsewhere (development only; the product is Windows-only): a key file
//!   in the app's local data dir.
//!
//! Also builds the single core [`ProviderTester`] (one HTTP client in
//! core, fixed HTTPS provider hosts, no redirects). The shell has no HTTP
//! client of its own and never falls back to a webview fetch.
//!
//! Fully async; only the caller in `setup` waits for it synchronously.

use std::sync::Arc;

use mornfold_core::clock::Clock;
use mornfold_core::platform::{KeyProvider, KeyProviderError, MasterKey};
use mornfold_core::vault::{ProviderTester, Vault};
use sqlx::SqlitePool;
use tauri::AppHandle;

/// Opens the vault and builds the provider tester. Never fails: problems
/// surface as `VaultStatus::Unavailable` (Turkish banner in the UI) or as a
/// tester that reports `Unreachable`, so the app always starts.
pub async fn init(
    app: &AppHandle,
    pool: SqlitePool,
    clock: Arc<dyn Clock>,
) -> (Arc<Vault>, Arc<ProviderTester>) {
    let provider = key_provider(app);
    let vault = Vault::open(pool, provider, clock).await;
    log::info!("kasa durumu: {:?}", vault.status());

    let tester = match ProviderTester::new() {
        Ok(t) => t,
        Err(e) => {
            log::error!("anahtar test istemcisi oluşturulamadı: {e}");
            ProviderTester::unavailable()
        }
    };
    (Arc::new(vault), Arc::new(tester))
}

/// Windows: Credential Manager (persistence=Local).
#[cfg(windows)]
fn key_provider(_app: &AppHandle) -> Arc<dyn KeyProvider> {
    use mornfold_core::vault::{KEYRING_SERVICE, KEYRING_USER, KeyringKeyProvider};

    match windows_native_keyring_store::Store::new() {
        Ok(store) => {
            keyring_core::set_default_store(store);
            Arc::new(KeyringKeyProvider::new(KEYRING_SERVICE, KEYRING_USER))
        }
        Err(e) => {
            log::error!("Kimlik Bilgisi Yöneticisi deposu açılamadı: {e}");
            Arc::new(UnavailableKeyProvider)
        }
    }
}

/// Non-Windows development builds: a local key file.
#[cfg(not(windows))]
fn key_provider(app: &AppHandle) -> Arc<dyn KeyProvider> {
    use mornfold_core::vault::FileKeyProvider;
    use tauri::Manager as _;

    match app.path().app_local_data_dir() {
        Ok(dir) => {
            log::warn!(
                "geliştirme anahtar dosyası kullanılıyor (yalnızca geliştirme; ürün Windows'a özeldir)"
            );
            Arc::new(FileKeyProvider::new(dir.join("dev-master.key")))
        }
        Err(e) => {
            log::error!("uygulama veri klasörü bulunamadı: {e}");
            Arc::new(UnavailableKeyProvider)
        }
    }
}

/// Provider used when no key store can be set up: every call reports
/// `Unavailable`, so the vault opens as `VaultStatus::Unavailable`.
struct UnavailableKeyProvider;

impl KeyProvider for UnavailableKeyProvider {
    fn load(&self) -> Result<Option<MasterKey>, KeyProviderError> {
        Err(unavailable())
    }

    fn store(&self, _key: &MasterKey) -> Result<(), KeyProviderError> {
        Err(unavailable())
    }

    fn delete(&self) -> Result<(), KeyProviderError> {
        Err(unavailable())
    }
}

fn unavailable() -> KeyProviderError {
    KeyProviderError::Unavailable("anahtar deposu kurulamadı".to_string())
}
