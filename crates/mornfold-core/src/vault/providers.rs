//! [`KeyProvider`] implementations for the vault master key.
//!
//! - [`KeyringKeyProvider`]: the production provider. On Windows the shell
//!   installs `windows-native-keyring-store` as keyring-core's default store
//!   (plan 01-12), so the key lives in Credential Manager with
//!   `persistence=Local` (the store's default, Enterprise, roams with domain
//!   profiles — Pitfall 13).
//! - [`FileKeyProvider`]: dev-only fallback for `tauri dev` on Linux. Never
//!   compiled for Windows.
//! - [`MemKeyProvider`]: in-memory provider for tests.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(not(windows))]
use std::path::PathBuf;

use zeroize::Zeroizing;

use crate::platform::{KeyProvider, KeyProviderError, MasterKey};

/// Credential Manager service name of the master key entry.
pub const KEYRING_SERVICE: &str = "Mornfold";
/// Credential Manager user name of the master key entry. No `.` in either
/// name, because the Windows store joins them as `user.service`.
pub const KEYRING_USER: &str = "vault-master-key-v1";

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Describes a keyring error WITHOUT any attached secret bytes
/// (`BadEncoding` / `BadDataFormat` carry the raw blob).
fn describe(e: &keyring_core::Error) -> String {
    use keyring_core::Error as E;
    match e {
        E::PlatformFailure(p) => format!("platform hatası: {p}"),
        E::NoStorageAccess(p) => format!("depoya erişim yok: {p}"),
        E::NoEntry => "kayıt yok".to_string(),
        E::BadEncoding(_) | E::BadDataFormat(..) => "kayıtlı veri biçimi bozuk".to_string(),
        E::BadStoreFormat(s) => format!("depo biçimi bozuk: {s}"),
        E::TooLong(attr, limit) => format!("{attr} çok uzun (sınır {limit})"),
        E::Invalid(attr, why) => format!("geçersiz {attr}: {why}"),
        E::Ambiguous(entries) => format!("{} eşleşen kayıt var", entries.len()),
        E::NoDefaultStore => "varsayılan anahtar deposu ayarlanmamış".to_string(),
        E::NotSupportedByStore(s) => format!("depo desteklemiyor: {s}"),
        _ => "bilinmeyen anahtar deposu hatası".to_string(),
    }
}

/// Master key stored through keyring-core's default store (Windows:
/// Credential Manager with `persistence=Local`).
///
/// The caller must have called `keyring_core::set_default_store` first.
/// Access is serialized through an internal mutex (the Windows store README
/// warns against touching one entry from several threads at once).
pub struct KeyringKeyProvider {
    service: String,
    user: String,
    use_modifiers: bool,
    guard: Mutex<()>,
}

impl KeyringKeyProvider {
    /// Production constructor: the entry is created with the
    /// `persistence=Local` modifier so the key never roams.
    pub fn new(service: &str, user: &str) -> KeyringKeyProvider {
        KeyringKeyProvider {
            service: service.to_string(),
            user: user.to_string(),
            use_modifiers: true,
            guard: Mutex::new(()),
        }
    }

    /// Same provider WITHOUT entry modifiers.
    ///
    /// Exists only because keyring-core's mock store rejects every modifier
    /// (`NotSupportedByStore`), so tests on Linux cannot use [`Self::new`].
    /// Never use it with the Windows store: it would fall back to the
    /// roaming Enterprise persistence.
    #[doc(hidden)]
    pub fn without_modifiers(service: &str, user: &str) -> KeyringKeyProvider {
        KeyringKeyProvider {
            use_modifiers: false,
            ..KeyringKeyProvider::new(service, user)
        }
    }

    fn entry(&self) -> Result<keyring_core::Entry, KeyProviderError> {
        let entry = if self.use_modifiers {
            keyring_core::Entry::new_with_modifiers(
                &self.service,
                &self.user,
                &HashMap::from([("persistence", "Local")]),
            )
        } else {
            keyring_core::Entry::new(&self.service, &self.user)
        };
        entry.map_err(|e| KeyProviderError::Unavailable(describe(&e)))
    }
}

impl KeyProvider for KeyringKeyProvider {
    fn load(&self) -> Result<Option<MasterKey>, KeyProviderError> {
        let _g = lock(&self.guard);
        match self.entry()?.get_secret() {
            Ok(bytes) => {
                let bytes = Zeroizing::new(bytes);
                MasterKey::from_bytes(&bytes).map(Some)
            }
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(KeyProviderError::Unavailable(describe(&e))),
        }
    }

    fn store(&self, key: &MasterKey) -> Result<(), KeyProviderError> {
        let _g = lock(&self.guard);
        self.entry()?
            .set_secret(key.as_bytes())
            .map_err(|e| KeyProviderError::Unavailable(describe(&e)))
    }

    fn delete(&self) -> Result<(), KeyProviderError> {
        let _g = lock(&self.guard);
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(e) => Err(KeyProviderError::Unavailable(describe(&e))),
        }
    }
}

/// Dev-only master key in a local file (base64, unix mode 0600).
///
/// Only for running the app on Linux during development; Windows builds
/// always use [`KeyringKeyProvider`]. Logs a loud warning on every load.
#[cfg(not(windows))]
pub struct FileKeyProvider {
    path: PathBuf,
    guard: Mutex<()>,
}

#[cfg(not(windows))]
impl FileKeyProvider {
    /// Uses (and on `store` creates) the key file at `path`.
    pub fn new(path: PathBuf) -> FileKeyProvider {
        FileKeyProvider {
            path,
            guard: Mutex::new(()),
        }
    }

    fn io_err(e: &std::io::Error) -> KeyProviderError {
        KeyProviderError::Unavailable(format!("anahtar dosyası: {}", e.kind()))
    }
}

#[cfg(not(windows))]
impl KeyProvider for FileKeyProvider {
    fn load(&self) -> Result<Option<MasterKey>, KeyProviderError> {
        use base64::Engine as _;

        let _g = lock(&self.guard);
        tracing::warn!(
            "geliştirme anahtar dosyası kullanılıyor; Windows dışı yalnızca geliştirme içindir"
        );
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => Zeroizing::new(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Self::io_err(&e)),
        };
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(text.trim())
            .map(Zeroizing::new)
            .map_err(|_| KeyProviderError::Corrupt("anahtar dosyası base64 değil".to_string()))?;
        MasterKey::from_bytes(&bytes).map(Some)
    }

    fn store(&self, key: &MasterKey) -> Result<(), KeyProviderError> {
        use base64::Engine as _;
        use std::io::Write as _;

        let _g = lock(&self.guard);
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Self::io_err(&e))?;
        }
        let encoded =
            Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(key.as_bytes()));

        let tmp = self.path.with_extension("tmp");
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp).map_err(|e| Self::io_err(&e))?;
        file.write_all(encoded.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|e| Self::io_err(&e))?;
        drop(file);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
                .map_err(|e| Self::io_err(&e))?;
        }
        std::fs::rename(&tmp, &self.path).map_err(|e| Self::io_err(&e))
    }

    fn delete(&self) -> Result<(), KeyProviderError> {
        let _g = lock(&self.guard);
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Self::io_err(&e)),
        }
    }
}

/// In-memory provider for tests. Always public (like `FakeClock`) so the
/// shell's tests can use it too.
pub struct MemKeyProvider {
    key: Mutex<Option<Zeroizing<[u8; MasterKey::LEN]>>>,
    failing: bool,
    store_calls: AtomicUsize,
}

impl MemKeyProvider {
    /// Empty provider (no key stored yet).
    pub fn new() -> MemKeyProvider {
        MemKeyProvider {
            key: Mutex::new(None),
            failing: false,
            store_calls: AtomicUsize::new(0),
        }
    }

    /// Provider that already holds `key`.
    pub fn with_key(key: MasterKey) -> MemKeyProvider {
        let p = MemKeyProvider::new();
        *lock(&p.key) = Some(Zeroizing::new(*key.as_bytes()));
        p
    }

    /// Provider whose every call fails with `Unavailable`.
    pub fn failing() -> MemKeyProvider {
        MemKeyProvider {
            failing: true,
            ..MemKeyProvider::new()
        }
    }

    /// Number of `store` calls so far (successful or not).
    pub fn store_calls(&self) -> usize {
        self.store_calls.load(Ordering::SeqCst)
    }

    fn check(&self) -> Result<(), KeyProviderError> {
        if self.failing {
            Err(KeyProviderError::Unavailable(
                "test sağlayıcısı başarısız".to_string(),
            ))
        } else {
            Ok(())
        }
    }
}

impl Default for MemKeyProvider {
    fn default() -> Self {
        MemKeyProvider::new()
    }
}

impl KeyProvider for MemKeyProvider {
    fn load(&self) -> Result<Option<MasterKey>, KeyProviderError> {
        self.check()?;
        match lock(&self.key).as_ref() {
            Some(bytes) => MasterKey::from_bytes(bytes.as_slice()).map(Some),
            None => Ok(None),
        }
    }

    fn store(&self, key: &MasterKey) -> Result<(), KeyProviderError> {
        self.store_calls.fetch_add(1, Ordering::SeqCst);
        self.check()?;
        *lock(&self.key) = Some(Zeroizing::new(*key.as_bytes()));
        Ok(())
    }

    fn delete(&self) -> Result<(), KeyProviderError> {
        self.check()?;
        *lock(&self.key) = None;
        Ok(())
    }
}
