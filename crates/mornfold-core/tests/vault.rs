//! Vault tests for plan 01-06 (SHELL-07, D-15, D-16, D-18).
//!
//! Provider-shaped sample values are assembled at runtime from split
//! literals so the source never contains a string that looks like a real
//! credential to secret scanners.

use std::sync::Arc;
use std::time::Duration;

use mornfold_core::clock::{Clock, FakeClock};
use mornfold_core::db;
use mornfold_core::platform::{KeyProvider, MasterKey};
use mornfold_core::state::VaultStatus;
use mornfold_core::vault::{
    KEYRING_SERVICE, KEYRING_USER, KeyringKeyProvider, MemKeyProvider, Vault, VaultError,
};
use secrecy::{ExposeSecret, SecretString};
use sqlx::SqlitePool;

const ANT: &str = concat!("sk-", "ant-");

fn anthropic_sample() -> String {
    format!("{ANT}api03-abcdefghijklmnopqrstuvwxyza1b2")
}

fn secret(s: &str) -> SecretString {
    SecretString::from(s)
}

fn clock() -> Arc<FakeClock> {
    FakeClock::new(1_760_000_000_000, "Europe/Istanbul")
}

async fn open_with(
    pool: &SqlitePool,
    provider: Arc<dyn KeyProvider>,
    clock: Arc<FakeClock>,
) -> Vault {
    let clock: Arc<dyn Clock> = clock;
    Vault::open(pool.clone(), provider, clock).await
}

async fn meta_rows(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM vault_meta")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn vault_fresh_install_generates_key() {
    let pool = db::open_memory().await.unwrap();
    let provider = Arc::new(MemKeyProvider::new());
    let vault = open_with(&pool, provider.clone(), clock()).await;

    assert_eq!(vault.status(), VaultStatus::Unlocked);
    assert_eq!(provider.store_calls(), 1);
    assert_eq!(meta_rows(&pool).await, 1);
    assert!(provider.load().unwrap().is_some());
}

#[tokio::test]
async fn vault_roundtrip_across_reopen() {
    let pool = db::open_memory().await.unwrap();
    let provider = Arc::new(MemKeyProvider::new());
    let value = anthropic_sample();
    {
        let vault = open_with(&pool, provider.clone(), clock()).await;
        let meta = vault.set("test", secret(&value)).await.unwrap();
        assert_eq!(meta.name, "test");
        assert_eq!(meta.masked_hint, "sk-ant-••••a1b2");
    }

    let vault = open_with(&pool, provider.clone(), clock()).await;
    assert_eq!(vault.status(), VaultStatus::Unlocked);
    assert_eq!(provider.store_calls(), 1, "reopen must not store a new key");
    let got = vault.get_for_connector("test").await.unwrap();
    assert_eq!(got.expose_secret(), value);

    // The DB never holds the plaintext.
    let ct: Vec<u8> = sqlx::query_scalar("SELECT ciphertext FROM secrets WHERE name = 'test'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!ct.windows(value.len()).any(|w| w == value.as_bytes()));
}

#[tokio::test]
async fn vault_key_mismatch() {
    let pool = db::open_memory().await.unwrap();
    let provider = Arc::new(MemKeyProvider::new());
    {
        let vault = open_with(&pool, provider.clone(), clock()).await;
        vault
            .set("test", secret(&anthropic_sample()))
            .await
            .unwrap();
    }

    let other = Arc::new(MemKeyProvider::with_key(MasterKey::generate()));
    let vault = open_with(&pool, other.clone(), clock()).await;
    assert_eq!(vault.status(), VaultStatus::KeyMismatch);
    assert_eq!(other.store_calls(), 0);

    let list = vault.list().await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "test");

    assert!(matches!(
        vault
            .set("other", secret("ornek-anahtar-1234567890a1b2"))
            .await,
        Err(VaultError::Locked(VaultStatus::KeyMismatch))
    ));
    assert!(matches!(
        vault.get_for_connector("test").await,
        Err(VaultError::Locked(VaultStatus::KeyMismatch))
    ));
}

#[tokio::test]
async fn vault_key_lost_never_regenerates() {
    let pool = db::open_memory().await.unwrap();
    {
        let vault = open_with(&pool, Arc::new(MemKeyProvider::new()), clock()).await;
        vault
            .set("test", secret(&anthropic_sample()))
            .await
            .unwrap();
    }

    let empty = Arc::new(MemKeyProvider::new());
    let vault = open_with(&pool, empty.clone(), clock()).await;
    assert_eq!(vault.status(), VaultStatus::KeyLost);
    assert_eq!(
        empty.store_calls(),
        0,
        "must never silently regenerate the key"
    );
    assert!(empty.load().unwrap().is_none());
    assert_eq!(meta_rows(&pool).await, 1, "old KCV row is kept");
    assert_eq!(vault.list().await.unwrap().len(), 1);
    assert!(matches!(
        vault.get_for_connector("test").await,
        Err(VaultError::Locked(VaultStatus::KeyLost))
    ));
}

#[tokio::test]
async fn vault_key_lost_when_only_meta_exists() {
    let pool = db::open_memory().await.unwrap();
    drop(open_with(&pool, Arc::new(MemKeyProvider::new()), clock()).await);

    let empty = Arc::new(MemKeyProvider::new());
    let vault = open_with(&pool, empty.clone(), clock()).await;
    assert_eq!(vault.status(), VaultStatus::KeyLost);
    assert_eq!(empty.store_calls(), 0);
}

#[tokio::test]
async fn vault_provider_unavailable() {
    let pool = db::open_memory().await.unwrap();
    let provider = Arc::new(MemKeyProvider::failing());
    let vault = open_with(&pool, provider.clone(), clock()).await;
    assert_eq!(vault.status(), VaultStatus::Unavailable);
    assert_eq!(meta_rows(&pool).await, 0);
    assert!(vault.list().await.unwrap().is_empty());
    assert!(matches!(
        vault.set("x", secret("ornek-anahtar-1234567890a1b2")).await,
        Err(VaultError::Locked(VaultStatus::Unavailable))
    ));
}

#[tokio::test]
async fn vault_reset_from_key_lost() {
    let pool = db::open_memory().await.unwrap();
    {
        let vault = open_with(&pool, Arc::new(MemKeyProvider::new()), clock()).await;
        vault.set("a", secret(&anthropic_sample())).await.unwrap();
        vault
            .set("b", secret("ornek-anahtar-1234567890a1b2"))
            .await
            .unwrap();
    }
    let old_kcv: Vec<u8> = sqlx::query_scalar("SELECT kcv FROM vault_meta")
        .fetch_one(&pool)
        .await
        .unwrap();

    let provider = Arc::new(MemKeyProvider::new());
    let vault = open_with(&pool, provider.clone(), clock()).await;
    assert_eq!(vault.status(), VaultStatus::KeyLost);

    vault.reset().await.unwrap();
    assert_eq!(vault.status(), VaultStatus::Unlocked);
    assert!(vault.list().await.unwrap().is_empty());
    assert_eq!(meta_rows(&pool).await, 1);
    let new_kcv: Vec<u8> = sqlx::query_scalar("SELECT kcv FROM vault_meta")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_ne!(old_kcv, new_kcv);
    assert_eq!(provider.store_calls(), 1);

    // Usable after reset, and the new key survives a reopen.
    vault
        .set("c", secret("ornek-anahtar-1234567890a1b2"))
        .await
        .unwrap();
    drop(vault);
    let vault = open_with(&pool, provider.clone(), clock()).await;
    assert_eq!(vault.status(), VaultStatus::Unlocked);
    assert_eq!(
        vault.get_for_connector("c").await.unwrap().expose_secret(),
        "ornek-anahtar-1234567890a1b2"
    );
}

#[tokio::test]
async fn vault_row_swap_fails() {
    let pool = db::open_memory().await.unwrap();
    let vault = open_with(&pool, Arc::new(MemKeyProvider::new()), clock()).await;
    vault
        .set("a", secret("ilk-deger-aaaaaaaaaaaa"))
        .await
        .unwrap();
    vault
        .set("b", secret("ikinci-deger-bbbbbbbbbbbb"))
        .await
        .unwrap();

    let read = |name: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_as::<_, (Vec<u8>, Vec<u8>)>(
                "SELECT ciphertext, nonce FROM secrets WHERE name = ?1",
            )
            .bind(name)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    let (ct_a, n_a) = read("a").await;
    let (ct_b, n_b) = read("b").await;
    for (name, ct, n) in [("a", &ct_b, &n_b), ("b", &ct_a, &n_a)] {
        sqlx::query("UPDATE secrets SET ciphertext = ?1, nonce = ?2 WHERE name = ?3")
            .bind(ct)
            .bind(n)
            .bind(name)
            .execute(&pool)
            .await
            .unwrap();
    }

    assert!(matches!(
        vault.get_for_connector("a").await,
        Err(VaultError::Crypto)
    ));
    assert!(matches!(
        vault.get_for_connector("b").await,
        Err(VaultError::Crypto)
    ));
}

#[tokio::test]
async fn vault_upsert_by_name() {
    let pool = db::open_memory().await.unwrap();
    let clock = clock();
    let vault = open_with(&pool, Arc::new(MemKeyProvider::new()), clock.clone()).await;

    let first = vault
        .set("anahtar", secret("ornek-anahtar-1234567890a1b2"))
        .await
        .unwrap();
    clock.advance(Duration::from_secs(60));
    let second = vault
        .set("anahtar", secret(&anthropic_sample()))
        .await
        .unwrap();

    assert_eq!(first.id, second.id);
    assert!(second.updated_at_ms > first.updated_at_ms);
    assert_eq!(first.masked_hint, "••••a1b2");
    assert_eq!(second.masked_hint, "sk-ant-••••a1b2");

    let list = vault.list().await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, first.id);
    assert_eq!(list[0].masked_hint, "sk-ant-••••a1b2");
    assert_eq!(
        vault
            .get_for_connector("anahtar")
            .await
            .unwrap()
            .expose_secret(),
        anthropic_sample()
    );
}

#[tokio::test]
async fn vault_validation() {
    let pool = db::open_memory().await.unwrap();
    let vault = open_with(&pool, Arc::new(MemKeyProvider::new()), clock()).await;
    let ok_value = "ornek-anahtar-1234567890a1b2";

    for bad_name in ["", "   ", &"a".repeat(65), "satır\nsonu", "sekme\tvar"] {
        assert!(
            matches!(
                vault.set(bad_name, secret(ok_value)).await,
                Err(VaultError::InvalidName)
            ),
            "name {bad_name:?} should be rejected"
        );
    }
    // 64 chars (multi-byte) is fine.
    assert!(vault.set(&"ş".repeat(64), secret(ok_value)).await.is_ok());

    let too_long = "x".repeat(8193);
    for bad_value in ["", "  \n", too_long.as_str()] {
        assert!(matches!(
            vault.set("ad", secret(bad_value)).await,
            Err(VaultError::InvalidValue)
        ));
    }
    assert!(vault.set("ad", secret(&"x".repeat(8192))).await.is_ok());
    assert_eq!(vault.list().await.unwrap().len(), 2);
}

#[tokio::test]
async fn vault_trims_value() {
    let pool = db::open_memory().await.unwrap();
    let vault = open_with(&pool, Arc::new(MemKeyProvider::new()), clock()).await;
    let padded = format!("  {}\n", anthropic_sample());

    let meta = vault.set("t", secret(&padded)).await.unwrap();
    assert_eq!(meta.masked_hint, "sk-ant-••••a1b2");
    assert_eq!(
        vault.get_for_connector("t").await.unwrap().expose_secret(),
        anthropic_sample()
    );
}

#[tokio::test]
async fn vault_delete_and_not_found() {
    let pool = db::open_memory().await.unwrap();
    let vault = open_with(&pool, Arc::new(MemKeyProvider::new()), clock()).await;
    let meta = vault
        .set("silinecek", secret("ornek-anahtar-1234567890a1b2"))
        .await
        .unwrap();

    vault.delete(&meta.id).await.unwrap();
    assert!(vault.list().await.unwrap().is_empty());
    assert!(matches!(
        vault.delete(&meta.id).await,
        Err(VaultError::NotFound)
    ));
    assert!(matches!(
        vault.get_for_connector("silinecek").await,
        Err(VaultError::NotFound)
    ));
}

#[tokio::test]
async fn vault_keyring_provider_mock_roundtrip() {
    keyring_core::set_default_store(keyring_core::mock::Store::new().unwrap());

    // The mock store rejects entry modifiers, so the production constructor
    // (persistence=Local) reports Unavailable here; the test uses the
    // modifier-free variant against the same mock.
    let with_mods = KeyringKeyProvider::new(KEYRING_SERVICE, KEYRING_USER);
    assert!(with_mods.load().is_err());

    let provider = KeyringKeyProvider::without_modifiers(KEYRING_SERVICE, KEYRING_USER);
    assert!(provider.load().unwrap().is_none());

    let key = MasterKey::generate();
    provider.store(&key).unwrap();
    let loaded = provider.load().unwrap().expect("key stored");
    assert_eq!(loaded.as_bytes(), key.as_bytes());

    provider.delete().unwrap();
    assert!(provider.load().unwrap().is_none());
    // Deleting a missing key is not an error.
    provider.delete().unwrap();
}

#[test]
fn vault_constants() {
    assert_eq!(KEYRING_SERVICE, "Mornfold");
    assert_eq!(KEYRING_USER, "vault-master-key-v1");
    assert_eq!(mornfold_core::vault::MAX_NAME_CHARS, 64);
    assert_eq!(mornfold_core::vault::MAX_VALUE_BYTES, 8192);
}
