//! All vault SQL: static statements with binds only (see `db.rs` policy).

use sqlx::SqlitePool;

use crate::error::CoreError;

/// A `vault_meta` row.
#[derive(sqlx::FromRow)]
pub(crate) struct MetaRow {
    pub(crate) kcv: Vec<u8>,
    pub(crate) kcv_nonce: Vec<u8>,
}

/// The encrypted part of a `secrets` row. Holds only ciphertext, never
/// plaintext, and still has no `Debug` so it cannot end up in logs.
#[derive(sqlx::FromRow)]
pub(crate) struct CipherRow {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) ciphertext: Vec<u8>,
    pub(crate) nonce: Vec<u8>,
    pub(crate) key_version: i64,
}

/// The non-secret part of a `secrets` row.
#[derive(sqlx::FromRow)]
pub(crate) struct ListRow {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) masked_hint: String,
    pub(crate) updated_at: i64,
}

pub(crate) async fn get_meta(
    pool: &SqlitePool,
    key_version: i64,
) -> Result<Option<MetaRow>, CoreError> {
    Ok(
        sqlx::query_as::<_, MetaRow>(
            "SELECT kcv, kcv_nonce FROM vault_meta WHERE key_version = ?1",
        )
        .bind(key_version)
        .fetch_optional(pool)
        .await?,
    )
}

pub(crate) async fn any_meta(pool: &SqlitePool) -> Result<bool, CoreError> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM vault_meta")
        .fetch_one(pool)
        .await?;
    Ok(n > 0)
}

pub(crate) async fn insert_meta(
    pool: &SqlitePool,
    key_version: i64,
    kcv: &[u8],
    kcv_nonce: &[u8],
    now_ms: i64,
) -> Result<(), CoreError> {
    sqlx::query(
        "INSERT INTO vault_meta (key_version, kcv, kcv_nonce, created_at) VALUES (?1, ?2, ?3, ?4)",
    )
    .bind(key_version)
    .bind(kcv)
    .bind(kcv_nonce)
    .bind(now_ms)
    .execute(pool)
    .await?;
    Ok(())
}

pub(crate) async fn count_secrets(pool: &SqlitePool) -> Result<i64, CoreError> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM secrets")
        .fetch_one(pool)
        .await?)
}

pub(crate) async fn first_secret(pool: &SqlitePool) -> Result<Option<CipherRow>, CoreError> {
    Ok(sqlx::query_as::<_, CipherRow>(
        "SELECT id, name, ciphertext, nonce, key_version FROM secrets ORDER BY created_at LIMIT 1",
    )
    .fetch_optional(pool)
    .await?)
}

pub(crate) async fn list(pool: &SqlitePool) -> Result<Vec<ListRow>, CoreError> {
    Ok(sqlx::query_as::<_, ListRow>(
        "SELECT id, name, masked_hint, updated_at FROM secrets ORDER BY name COLLATE NOCASE, name",
    )
    .fetch_all(pool)
    .await?)
}

pub(crate) async fn find_by_name(
    pool: &SqlitePool,
    name: &str,
) -> Result<Option<CipherRow>, CoreError> {
    Ok(sqlx::query_as::<_, CipherRow>(
        "SELECT id, name, ciphertext, nonce, key_version FROM secrets WHERE name = ?1",
    )
    .bind(name)
    .fetch_optional(pool)
    .await?)
}

#[allow(dead_code)] // used by Vault::test_saved (Task 3)
pub(crate) async fn find_by_id(
    pool: &SqlitePool,
    id: &str,
) -> Result<Option<CipherRow>, CoreError> {
    Ok(sqlx::query_as::<_, CipherRow>(
        "SELECT id, name, ciphertext, nonce, key_version FROM secrets WHERE id = ?1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

pub(crate) async fn find_id_by_name(
    pool: &SqlitePool,
    name: &str,
) -> Result<Option<String>, CoreError> {
    Ok(sqlx::query_scalar("SELECT id FROM secrets WHERE name = ?1")
        .bind(name)
        .fetch_optional(pool)
        .await?)
}

/// Fields written by an insert or update of a secret row.
pub(crate) struct SecretWrite<'a> {
    pub(crate) id: &'a str,
    pub(crate) name: &'a str,
    pub(crate) ciphertext: &'a [u8],
    pub(crate) nonce: &'a [u8],
    pub(crate) key_version: i64,
    pub(crate) masked_hint: &'a str,
    pub(crate) now_ms: i64,
}

pub(crate) async fn insert_secret(pool: &SqlitePool, w: &SecretWrite<'_>) -> Result<(), CoreError> {
    sqlx::query(
        "INSERT INTO secrets (id, name, ciphertext, nonce, key_version, masked_hint, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
    )
    .bind(w.id)
    .bind(w.name)
    .bind(w.ciphertext)
    .bind(w.nonce)
    .bind(w.key_version)
    .bind(w.masked_hint)
    .bind(w.now_ms)
    .execute(pool)
    .await?;
    Ok(())
}

pub(crate) async fn update_secret(pool: &SqlitePool, w: &SecretWrite<'_>) -> Result<(), CoreError> {
    sqlx::query(
        "UPDATE secrets SET ciphertext = ?2, nonce = ?3, key_version = ?4, masked_hint = ?5, updated_at = ?6 \
         WHERE id = ?1",
    )
    .bind(w.id)
    .bind(w.ciphertext)
    .bind(w.nonce)
    .bind(w.key_version)
    .bind(w.masked_hint)
    .bind(w.now_ms)
    .execute(pool)
    .await?;
    Ok(())
}

pub(crate) async fn get_list_row(
    pool: &SqlitePool,
    id: &str,
) -> Result<Option<ListRow>, CoreError> {
    Ok(sqlx::query_as::<_, ListRow>(
        "SELECT id, name, masked_hint, updated_at FROM secrets WHERE id = ?1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

/// Deletes one row; returns whether a row existed.
pub(crate) async fn delete_secret(pool: &SqlitePool, id: &str) -> Result<bool, CoreError> {
    let done = sqlx::query("DELETE FROM secrets WHERE id = ?1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Removes every secret and every key check value in one transaction.
pub(crate) async fn delete_all(pool: &SqlitePool) -> Result<(), CoreError> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM secrets").execute(&mut *tx).await?;
    sqlx::query("DELETE FROM vault_meta")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
