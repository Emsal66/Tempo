//! Windows Credential Manager round trip for the vault master key
//! (plan 01-12, D-18, SHELL-07). Runs only in the windows CI job.
//!
//! Uses the production store and the production `KeyringKeyProvider::new`
//! (persistence=Local) with a unique throwaway user name, and always deletes
//! the entry again.
#![cfg(windows)]

use mornfold_core::platform::{KeyProvider, MasterKey};
use mornfold_core::vault::{KEYRING_SERVICE, KeyringKeyProvider};

fn unique_user() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    // No "." in the name: the Windows store joins user and service with ".".
    format!("vault-master-key-test-{nanos}-{}", std::process::id())
}

#[test]
fn credman_roundtrip() {
    keyring_core::set_default_store(
        windows_native_keyring_store::Store::new().expect("Credential Manager store"),
    );
    let provider = KeyringKeyProvider::new(KEYRING_SERVICE, &unique_user());

    let key = MasterKey::generate();
    let expected = *key.as_bytes();
    provider.store(&key).expect("store master key");

    let loaded = provider.load().expect("load master key");
    let outcome = loaded.as_ref().map(|k| *k.as_bytes() == expected);

    provider.delete().expect("delete master key");
    assert_eq!(outcome, Some(true), "loaded key must equal the stored key");
    assert!(
        provider.load().expect("load after delete").is_none(),
        "key must be gone after delete"
    );
}
