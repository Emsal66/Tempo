//! Canary test for plan 01-06 (Pitfall 9, SHELL-07): a secret written
//! through the vault must never appear in the DB file, its WAL/SHM, the
//! tracing output, Debug/serde output of metadata or any error text.
//!
//! The canary is assembled at runtime from split literals so the source
//! never contains a credential-shaped string.

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use mornfold_core::clock::{Clock, FakeClock};
use mornfold_core::db;
use mornfold_core::platform::KeyProvider;
use mornfold_core::vault::{MemKeyProvider, SecretMeta, Vault, VaultError};
use secrecy::{ExposeSecret, SecretString};

const NEEDLE: &str = concat!("CANARY-", "0123456789abcdef");

fn canary() -> String {
    format!("{}{}{NEEDLE}", "sk-", "ant-")
}

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

fn assert_file_clean(path: &Path) {
    if let Ok(bytes) = std::fs::read(path) {
        assert!(
            !contains(&bytes, NEEDLE),
            "canary found in {}",
            path.file_name().unwrap().to_string_lossy()
        );
    }
}

fn assert_meta_clean(meta: &SecretMeta) {
    assert!(!format!("{meta:?}").contains(NEEDLE));
    assert!(!serde_json::to_string(meta).unwrap().contains(NEEDLE));
}

fn assert_err_clean(err: &VaultError) {
    assert!(!err.to_string().contains(NEEDLE));
    assert!(!format!("{err:?}").contains(NEEDLE));
}

#[test]
fn canary_no_plaintext() {
    let capture = Capture::default();
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("mornfold.db");
    let wal = dir.path().join("mornfold.db-wal");
    let shm = dir.path().join("mornfold.db-shm");

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        let pool = db::open(&db_path).await.unwrap();
        let provider: Arc<dyn KeyProvider> = Arc::new(MemKeyProvider::new());
        let clock: Arc<dyn Clock> = FakeClock::new(1_760_000_000_000, "UTC");
        let vault = Vault::open(pool.clone(), provider, clock).await;

        let first = vault
            .set("canary", SecretString::from(canary()))
            .await
            .unwrap();
        assert_meta_clean(&first);
        let updated = vault
            .set("canary", SecretString::from(format!(" {}-v2\n", canary())))
            .await
            .unwrap();
        assert_meta_clean(&updated);

        // The value does round-trip (so the needle really went through).
        let back = vault.get_for_connector("canary").await.unwrap();
        assert!(back.expose_secret().contains(NEEDLE));
        assert!(!format!("{back:?}").contains(NEEDLE));
        drop(back);

        for meta in vault.list().await.unwrap() {
            assert_meta_clean(&meta);
        }

        // Invalid calls carrying the canary: errors never echo the value.
        let errors = [
            vault
                .set("", SecretString::from(canary()))
                .await
                .unwrap_err(),
            vault
                .set("bad\nname", SecretString::from(canary()))
                .await
                .unwrap_err(),
            vault
                .set(&"a".repeat(65), SecretString::from(canary()))
                .await
                .unwrap_err(),
            vault
                .set("big", SecretString::from(canary().repeat(400)))
                .await
                .unwrap_err(),
            vault.delete("missing-id").await.unwrap_err(),
            vault.get_for_connector("missing").await.unwrap_err(),
        ];
        for err in &errors {
            assert_err_clean(err);
        }

        // Check the files while the pool is open (WAL/SHM present) ...
        assert_file_clean(&db_path);
        assert_file_clean(&wal);
        assert_file_clean(&shm);

        drop(vault);
        db::close(&pool).await;
    });

    // ... and after the WAL was checkpointed into the main file.
    assert_file_clean(&db_path);
    assert_file_clean(&wal);
    assert_file_clean(&shm);

    let logs = capture.0.lock().unwrap().clone();
    let log_text = String::from_utf8_lossy(&logs);
    assert!(
        log_text.contains("canary"),
        "the vault should log the secret name, proving the capture works"
    );
    assert!(!contains(&logs, NEEDLE), "canary found in tracing output");
}
