//! Notification history and single-use action tokens (D-08).
//!
//! Every toast has a `notifications` row. Its id doubles as the action token
//! for `mornfold://act/*` buttons: a token is valid only if the row exists,
//! is younger than [`TOKEN_TTL_MS`] and has not been consumed. Consumption is
//! one atomic `UPDATE`, so a replayed click or a link from a web page or a
//! second-instance argv cannot mute sounds or trigger the update prompt.
//!
//! All SQL is static (`&'static str`) with binds only.

use std::time::{Duration, UNIX_EPOCH};

use sqlx::SqlitePool;
use ulid::Ulid;

use super::deeplink::{ActAction, DeepLink, MuteDuration, Route};
use crate::error::CoreError;

/// How long an action token stays valid: 7 days.
pub const TOKEN_TTL_MS: i64 = 7 * 24 * 3_600_000;

/// Why an action token was refused.
#[derive(Debug, thiserror::Error)]
pub enum TokenError {
    #[error("bildirim bulunamadı")]
    Unknown,
    #[error("bu bildirim eylemi zaten kullanıldı")]
    AlreadyUsed,
    #[error("bu bildirim eyleminin süresi doldu")]
    Expired,
    #[error(transparent)]
    Core(#[from] CoreError),
}

impl From<sqlx::Error> for TokenError {
    fn from(e: sqlx::Error) -> Self {
        TokenError::Core(CoreError::Db(e))
    }
}

/// What an authorized deep link allows the shell to do. Only local effects:
/// navigation, a local mute, or the user-visible update prompt (ACT-05).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Authorized {
    Navigate(Route),
    Mute(MuteDuration),
    Update,
}

/// Records a notification and returns its ULID id (the action token).
pub async fn create(
    pool: &SqlitePool,
    source: &str,
    title: &str,
    body: &str,
    route: Route,
    now_ms: i64,
) -> Result<String, CoreError> {
    let millis = u64::try_from(now_ms).unwrap_or(0);
    let id = Ulid::from_datetime(UNIX_EPOCH + Duration::from_millis(millis)).to_string();
    sqlx::query(
        "INSERT INTO notifications (id, source, title, body, route, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind(&id)
    .bind(source)
    .bind(title)
    .bind(body)
    .bind(route.as_path())
    .bind(now_ms)
    .execute(pool)
    .await?;
    Ok(id)
}

/// Consumes an action token exactly once. Consuming also marks the
/// notification read (a button click counts as reading it), so the tray
/// unread dot clears. On failure nothing is changed.
pub async fn consume_token(pool: &SqlitePool, id: &str, now_ms: i64) -> Result<(), TokenError> {
    let oldest_valid = now_ms.saturating_sub(TOKEN_TTL_MS);
    let done = sqlx::query(
        "UPDATE notifications SET consumed_at = ?1, read_at = COALESCE(read_at, ?1) \
         WHERE id = ?2 AND consumed_at IS NULL AND created_at >= ?3",
    )
    .bind(now_ms)
    .bind(id)
    .bind(oldest_valid)
    .execute(pool)
    .await?;
    if done.rows_affected() == 1 {
        return Ok(());
    }

    let row: Option<(Option<i64>, i64)> =
        sqlx::query_as("SELECT consumed_at, created_at FROM notifications WHERE id = ?1")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    match row {
        None => Err(TokenError::Unknown),
        Some((Some(_), _)) => Err(TokenError::AlreadyUsed),
        Some((None, _)) => Err(TokenError::Expired),
    }
}

/// Marks one notification read. Idempotent; unknown ids are ignored.
pub async fn mark_read(pool: &SqlitePool, id: &str, now_ms: i64) -> Result<(), CoreError> {
    sqlx::query("UPDATE notifications SET read_at = ?1 WHERE id = ?2 AND read_at IS NULL")
        .bind(now_ms)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Marks every unread notification read. Called when the main window is
/// shown or the notifications view opens. Returns how many rows changed, so
/// the shell can skip publishing a tray update when nothing changed.
pub async fn mark_all_read(pool: &SqlitePool, now_ms: i64) -> Result<u32, CoreError> {
    let done = sqlx::query("UPDATE notifications SET read_at = ?1 WHERE read_at IS NULL")
        .bind(now_ms)
        .execute(pool)
        .await?;
    Ok(u32::try_from(done.rows_affected()).unwrap_or(u32::MAX))
}

/// Number of unread notifications (drives the tray dot).
pub async fn unread_count(pool: &SqlitePool) -> Result<u32, CoreError> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notifications WHERE read_at IS NULL")
        .fetch_one(pool)
        .await?;
    Ok(u32::try_from(count).unwrap_or(u32::MAX))
}

/// The `source` a notification was created with (`"system"`, `"updates"`),
/// or `None` for unknown ids. Lets the shell pick the Settings section when
/// a toast is activated.
pub async fn source_of(pool: &SqlitePool, id: &str) -> Result<Option<String>, CoreError> {
    let source: Option<String> =
        sqlx::query_scalar("SELECT source FROM notifications WHERE id = ?1")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    Ok(source)
}

/// Decides what a parsed deep link may do.
///
/// - `Open` needs no token; a notification id marks that row read (unknown
///   ids are ignored) but never consumes it.
/// - `Act` requires a fresh, unconsumed token, which is consumed here.
pub async fn authorize(
    pool: &SqlitePool,
    link: &DeepLink,
    now_ms: i64,
) -> Result<Authorized, TokenError> {
    match link {
        DeepLink::Open {
            route,
            notification_id,
        } => {
            if let Some(id) = notification_id {
                mark_read(pool, id, now_ms).await?;
            }
            Ok(Authorized::Navigate(*route))
        }
        DeepLink::Act {
            action,
            notification_id,
        } => {
            consume_token(pool, notification_id, now_ms).await?;
            Ok(match action {
                ActAction::Mute { duration } => Authorized::Mute(*duration),
                ActAction::Update => Authorized::Update,
            })
        }
    }
}
