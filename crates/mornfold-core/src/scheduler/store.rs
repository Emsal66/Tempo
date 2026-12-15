//! All scheduler SQL. Static `&'static str` statements with binds only.

use sqlx::SqlitePool;

use super::{HEARTBEAT, JobDef};
use crate::error::CoreError;
use crate::state::{Health, JobRunView, RunStatus};

/// Consecutive failures at which overall health becomes `Degraded`.
const DEGRADED_FAILURES: i64 = 3;

/// A due job as read by the tick.
#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct DueJob {
    pub id: String,
    pub interval_sec: i64,
    pub timeout_sec: i64,
    pub next_run_at: i64,
    pub consecutive_failures: i64,
    pub pausable: bool,
}

#[derive(Debug, sqlx::FromRow)]
struct RunRow {
    id: String,
    job_id: String,
    scheduled_for: i64,
    started_at: i64,
    finished_at: Option<i64>,
    status: String,
    catch_up: bool,
    error: Option<String>,
}

impl From<RunRow> for JobRunView {
    fn from(r: RunRow) -> Self {
        JobRunView {
            id: r.id,
            job_id: r.job_id,
            scheduled_for_ms: r.scheduled_for,
            started_at_ms: r.started_at,
            finished_at_ms: r.finished_at,
            status: status_from_str(&r.status),
            catch_up: r.catch_up,
            error: r.error,
        }
    }
}

/// DB text for a run status (matches the enum variant names).
pub(crate) fn status_str(s: RunStatus) -> &'static str {
    match s {
        RunStatus::Running => "Running",
        RunStatus::Ok => "Ok",
        RunStatus::Failed => "Failed",
        RunStatus::TimedOut => "TimedOut",
    }
}

fn status_from_str(s: &str) -> RunStatus {
    match s {
        "Running" => RunStatus::Running,
        "Ok" => RunStatus::Ok,
        "TimedOut" => RunStatus::TimedOut,
        _ => RunStatus::Failed,
    }
}

/// Inserts a job on first sight. Existing rows keep their `next_run_at`;
/// interval, timeout and pausable follow the code definition.
pub(crate) async fn upsert_job(
    pool: &SqlitePool,
    def: &JobDef,
    first_next_run_at: i64,
) -> Result<(), CoreError> {
    sqlx::query(
        "INSERT INTO jobs (id, kind, interval_sec, timeout_sec, next_run_at, enabled, pausable) \
         VALUES (?1, ?1, ?2, ?3, ?4, 1, ?5) \
         ON CONFLICT(id) DO UPDATE SET interval_sec = excluded.interval_sec, \
         timeout_sec = excluded.timeout_sec, pausable = excluded.pausable",
    )
    .bind(def.id)
    .bind(def.interval_sec)
    .bind(def.timeout_sec)
    .bind(first_next_run_at)
    .bind(def.pausable)
    .execute(pool)
    .await?;
    Ok(())
}

/// Makes a startup job due now unless it is already due earlier.
pub(crate) async fn make_due_by(pool: &SqlitePool, id: &str, now_ms: i64) -> Result<(), CoreError> {
    sqlx::query("UPDATE jobs SET next_run_at = MIN(next_run_at, ?1) WHERE id = ?2")
        .bind(now_ms)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Marks runs left `Running` by a previous process (crash, forced quit) as
/// failed, so the status screen never shows a run that will never finish.
pub(crate) async fn fail_interrupted_runs(
    pool: &SqlitePool,
    now_ms: i64,
) -> Result<u64, CoreError> {
    let res = sqlx::query(
        "UPDATE job_runs SET status = 'Failed', error = 'interrupted', finished_at = ?1 \
         WHERE status = 'Running'",
    )
    .bind(now_ms)
    .execute(pool)
    .await?;
    Ok(res.rows_affected())
}

/// Enabled jobs due at `now_ms`, oldest slot first ("sırayla").
pub(crate) async fn due_jobs(pool: &SqlitePool, now_ms: i64) -> Result<Vec<DueJob>, CoreError> {
    let rows = sqlx::query_as::<_, DueJob>(
        "SELECT id, interval_sec, timeout_sec, next_run_at, consecutive_failures, pausable \
         FROM jobs WHERE enabled = 1 AND next_run_at <= ?1 ORDER BY next_run_at, id",
    )
    .bind(now_ms)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Records the start of a run.
pub(crate) async fn insert_run(pool: &SqlitePool, run: &JobRunView) -> Result<(), CoreError> {
    sqlx::query(
        "INSERT INTO job_runs (id, job_id, scheduled_for, started_at, finished_at, status, catch_up, error) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )
    .bind(&run.id)
    .bind(&run.job_id)
    .bind(run.scheduled_for_ms)
    .bind(run.started_at_ms)
    .bind(run.finished_at_ms)
    .bind(status_str(run.status))
    .bind(run.catch_up)
    .bind(&run.error)
    .execute(pool)
    .await?;
    Ok(())
}

/// Records the outcome of a run.
pub(crate) async fn finish_run(pool: &SqlitePool, run: &JobRunView) -> Result<(), CoreError> {
    sqlx::query("UPDATE job_runs SET finished_at = ?1, status = ?2, error = ?3 WHERE id = ?4")
        .bind(run.finished_at_ms)
        .bind(status_str(run.status))
        .bind(&run.error)
        .bind(&run.id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Updates a job after a run. `next_run_at` is computed from the tick time
/// by the caller (never from the old slot).
pub(crate) async fn finish_job(
    pool: &SqlitePool,
    id: &str,
    last_run_at: i64,
    status: RunStatus,
    error: Option<&str>,
    consecutive_failures: i64,
    next_run_at: i64,
) -> Result<(), CoreError> {
    sqlx::query(
        "UPDATE jobs SET last_run_at = ?1, last_status = ?2, last_error = ?3, \
         consecutive_failures = ?4, next_run_at = ?5 WHERE id = ?6",
    )
    .bind(last_run_at)
    .bind(status_str(status))
    .bind(error)
    .bind(consecutive_failures)
    .bind(next_run_at)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// The most recent runs, newest first.
pub async fn recent_runs(pool: &SqlitePool, limit: i64) -> Result<Vec<JobRunView>, CoreError> {
    let rows = sqlx::query_as::<_, RunRow>(
        "SELECT id, job_id, scheduled_for, started_at, finished_at, status, catch_up, error \
         FROM job_runs ORDER BY started_at DESC, id DESC LIMIT ?1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(JobRunView::from).collect())
}

/// When the heartbeat last ran ("son kontrol"), `None` if never.
pub async fn last_check_at(pool: &SqlitePool) -> Result<Option<i64>, CoreError> {
    let v: Option<Option<i64>> = sqlx::query_scalar("SELECT last_run_at FROM jobs WHERE id = ?1")
        .bind(HEARTBEAT.id)
        .fetch_optional(pool)
        .await?;
    Ok(v.flatten())
}

/// Overall background health.
///
/// - `Error`: the heartbeat is older than 3× its interval, counted from the
///   later of its last run and `awake_since_ms` (time asleep does not count).
/// - `Degraded`: some enabled job failed 3 or more times in a row.
/// - `Ok` otherwise.
pub async fn health(
    pool: &SqlitePool,
    now_ms: i64,
    awake_since_ms: i64,
) -> Result<Health, CoreError> {
    let stale_after_ms = 3 * HEARTBEAT.interval_sec * 1000;
    let last = last_check_at(pool).await?.unwrap_or(0);
    if now_ms - last.max(awake_since_ms) > stale_after_ms {
        return Ok(Health::Error);
    }
    let failing: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM jobs WHERE enabled = 1 AND consecutive_failures >= ?1",
    )
    .bind(DEGRADED_FAILURES)
    .fetch_one(pool)
    .await?;
    if failing > 0 {
        Ok(Health::Degraded)
    } else {
        Ok(Health::Ok)
    }
}
