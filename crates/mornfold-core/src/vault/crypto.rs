//! AES-256-GCM sealing for vault rows and the key check value (D-18).
//!
//! Every write uses a fresh random 96-bit nonce. Secret ciphertext is bound
//! to its row through the AAD `mornfold:secret:v1:{id}:{key_version}`, so a
//! ciphertext copied into another row fails authentication instead of
//! decrypting to the wrong secret. Nothing in this module derives `Debug`
//! on a type that holds plaintext or key bytes.

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, Generate, KeyInit, Nonce, Payload};
use zeroize::Zeroizing;

use crate::platform::MasterKey;

/// The key version written by this build. Rows carry it so a future key
/// rotation can tell old ciphertext apart.
pub(crate) const KEY_VERSION: i64 = 1;

/// Known plaintext sealed into `vault_meta.kcv`.
pub(crate) const KCV_PLAINTEXT: &[u8] = b"mornfold-kcv";

/// AAD of the key check value.
pub(crate) const KCV_AAD: &[u8] = b"mornfold:kcv:v1";

/// AES-GCM nonce length in bytes (96 bits).
const NONCE_LEN: usize = 12;

/// Opaque crypto failure. Carries no data on purpose.
pub(crate) struct CryptoError;

/// Ciphertext (with the GCM tag appended) and its nonce.
pub(crate) struct Sealed {
    pub(crate) ciphertext: Vec<u8>,
    pub(crate) nonce: Vec<u8>,
}

/// AAD binding a secret's ciphertext to its row id and key version.
/// (This `format!` builds AAD bytes, never SQL.)
pub(crate) fn secret_aad(id: &str, key_version: i64) -> Vec<u8> {
    format!("mornfold:secret:v1:{id}:{key_version}").into_bytes()
}

fn cipher(key: &MasterKey) -> Result<Aes256Gcm, CryptoError> {
    Aes256Gcm::new_from_slice(key.as_bytes()).map_err(|_| CryptoError)
}

/// Encrypts `plaintext` under `key` with a fresh random nonce.
pub(crate) fn seal(key: &MasterKey, plaintext: &[u8], aad: &[u8]) -> Result<Sealed, CryptoError> {
    let cipher = cipher(key)?;
    let nonce = Nonce::<Aes256Gcm>::generate();
    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| CryptoError)?;
    Ok(Sealed {
        ciphertext,
        nonce: nonce.to_vec(),
    })
}

/// Decrypts and authenticates. The plaintext buffer is wiped on drop.
pub(crate) fn open(
    key: &MasterKey,
    ciphertext: &[u8],
    nonce: &[u8],
    aad: &[u8],
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    if nonce.len() != NONCE_LEN {
        return Err(CryptoError);
    }
    let nonce = Nonce::<Aes256Gcm>::try_from(nonce).map_err(|_| CryptoError)?;
    let cipher = cipher(key)?;
    cipher
        .decrypt(
            &nonce,
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| CryptoError)
}

/// Seals the key check value for `vault_meta`.
pub(crate) fn seal_kcv(key: &MasterKey) -> Result<Sealed, CryptoError> {
    seal(key, KCV_PLAINTEXT, KCV_AAD)
}

/// True when `key` opens the stored key check value.
pub(crate) fn kcv_matches(key: &MasterKey, kcv: &[u8], kcv_nonce: &[u8]) -> bool {
    open(key, kcv, kcv_nonce, KCV_AAD).is_ok_and(|plain| plain.as_slice() == KCV_PLAINTEXT)
}
