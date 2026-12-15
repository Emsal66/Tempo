//! Scheduler tests (plan 01-05, SHELL-06 + pause half of SHELL-02).
//!
//! Everything runs against an in-memory DB and a `FakeClock`, so wall-clock
//! jumps (sleep, hibernate) are simulated exactly.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use mornfold_core::clock::{Clock, FakeClock};
use mornfold_core::platform::PowerEvent;
use mornfold_core::scheduler::{
    self, DEMO_CHECK, GAP_THRESHOLD_MS, HEARTBEAT, JobContext, JobDef, JobFuture, JobHandler,
    ResumeCause, Scheduler, SchedulerSignals, TickCause, UPDATE_CHECK,
};
use mornfold_core::state::{Health, PauseChoice, RunStatus};
use mornfold_core::{db, pause};
use sqlx::SqlitePool;
use tokio::sync::{mpsc, watch};

/// 2026-10-18T11:20:00Z, an arbitrary fixed start instant.
const T0: i64 = 1_792_322_400_000;
const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;

type Log = Arc<Mutex<Vec<JobContext>>>;

fn ok() -> JobHandler {
    Arc::new(|_ctx: JobContext| -> JobFuture { Box::pin(async { Ok(()) }) })
}

fn recording(log: Log) -> JobHandler {
    Arc::new(move |ctx: JobContext| -> JobFuture {
        log.lock().unwrap().push(ctx);
        Box::pin(async { Ok(()) })
    })
}

fn panicking() -> JobHandler {
    Arc::new(|_ctx: JobContext| -> JobFuture { Box::pin(async { panic!("boom") }) })
}

fn failing(msg: String) -> JobHandler {
    Arc::new(move |_ctx: JobContext| -> JobFuture {
        let msg = msg.clone();
        Box::pin(async move { Err(msg) })
    })
}

fn sleeping(secs: u64) -> JobHandler {
    Arc::new(move |_ctx: JobContext| -> JobFuture {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_secs(secs)).await;
            Ok(())
        })
    })
}

fn custom(id: &'static str, interval_sec: i64, timeout_sec: i64, startup: bool) -> JobDef {
    JobDef {
        id,
        interval_sec,
        timeout_sec,
        pausable: true,
        run_at_startup: startup,
    }
}

async fn setup(
    jobs: Vec<(JobDef, JobHandler)>,
    start_ms: i64,
) -> (SqlitePool, Arc<FakeClock>, Scheduler) {
    let pool = db::open_memory().await.unwrap();
    let clock = FakeClock::new(start_ms, "Europe/Istanbul");
    let sched = scheduler_on(&pool, &clock, jobs).await;
    (pool, clock, sched)
}

async fn scheduler_on(
    pool: &SqlitePool,
    clock: &Arc<FakeClock>,
    jobs: Vec<(JobDef, JobHandler)>,
) -> Scheduler {
    let dyn_clock: Arc<dyn Clock> = clock.clone();
    let mut sched = Scheduler::new(pool.clone(), dyn_clock);
    for (def, handler) in jobs {
        sched.register(def, handler);
    }
    sched.ensure_jobs().await.unwrap();
    sched
}

async fn next_run_at(pool: &SqlitePool, id: &str) -> i64 {
    sqlx::query_scalar("SELECT next_run_at FROM jobs WHERE id = ?1")
        .bind(id.to_owned())
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn consecutive_failures(pool: &SqlitePool, id: &str) -> i64 {
    sqlx::query_scalar("SELECT consecutive_failures FROM jobs WHERE id = ?1")
        .bind(id.to_owned())
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn count(pool: &SqlitePool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

fn advance_ms(clock: &FakeClock, ms: i64) {
    clock.advance(Duration::from_millis(u64::try_from(ms).unwrap()));
}

// ---------------------------------------------------------------- catch-up

#[tokio::test]
async fn catch_up_after_8h_gap() {
    let log: Log = Arc::default();
    let (pool, clock, sched) = setup(
        vec![
            (HEARTBEAT, recording(log.clone())),
            (DEMO_CHECK, recording(log.clone())),
        ],
        T0,
    )
    .await;

    // Normal start: heartbeat is a startup job and runs on time.
    let first = sched.tick(TickCause::Timer).await.unwrap();
    assert_eq!(first.runs.len(), 1);
    assert_eq!(first.runs[0].job_id, "heartbeat");
    assert!(!first.runs[0].catch_up);
    assert_eq!(first.resume, None);
    log.lock().unwrap().clear();

    // The PC sleeps for 8 hours.
    advance_ms(&clock, 8 * HOUR);
    let now = clock.now_ms();
    let report = sched.tick(TickCause::Timer).await.unwrap();

    assert_eq!(report.now_ms, now);
    assert_eq!(report.resume, Some(ResumeCause::ClockGap));
    assert_eq!(report.runs.len(), 2, "each overdue job runs exactly once");
    assert_eq!(report.catch_up_count, 2);
    // Ordered by original next_run_at: heartbeat (T0+5m) before demo (T0+15m).
    assert_eq!(report.runs[0].job_id, "heartbeat");
    assert_eq!(report.runs[0].scheduled_for_ms, T0 + 5 * MIN);
    assert_eq!(report.runs[1].job_id, "demo_check");
    assert_eq!(report.runs[1].scheduled_for_ms, T0 + 15 * MIN);
    assert!(report.runs.iter().all(|r| r.catch_up));
    assert!(report.runs.iter().all(|r| r.status == RunStatus::Ok));

    // Handlers saw the same order and the catch-up flag.
    let seen: Vec<(String, bool)> = log
        .lock()
        .unwrap()
        .iter()
        .map(|c| (c.job_id.clone(), c.catch_up))
        .collect();
    assert_eq!(
        seen,
        vec![
            ("heartbeat".to_owned(), true),
            ("demo_check".to_owned(), true)
        ]
    );

    // Exactly 2 job_runs rows for this tick, both catch_up = 1.
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT job_id, catch_up FROM job_runs WHERE started_at = ?1 ORDER BY scheduled_for, id",
    )
    .bind(now)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![("heartbeat".to_owned(), 1), ("demo_check".to_owned(), 1)]
    );

    // Rescheduled from the tick time, not from the old slot.
    assert_eq!(next_run_at(&pool, "heartbeat").await, now + 300_000);
    assert_eq!(next_run_at(&pool, "demo_check").await, now + 900_000);
    assert_eq!(sched.last_catch_up_count(), 2);
    assert_eq!(sched.last_resume_ms(), Some(now));
}

#[tokio::test]
async fn catch_up_no_burst() {
    let (pool, clock, sched) = setup(vec![(HEARTBEAT, ok()), (DEMO_CHECK, ok())], T0).await;
    sched.tick(TickCause::Timer).await.unwrap();
    advance_ms(&clock, 8 * HOUR);
    let report = sched.tick(TickCause::Timer).await.unwrap();
    assert_eq!(report.runs.len(), 2);

    // Same instant again: nothing is due any more.
    let again = sched.tick(TickCause::Timer).await.unwrap();
    assert!(again.runs.is_empty());
    assert_eq!(again.catch_up_count, 0);
    assert_eq!(again.resume, None);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM job_runs").await, 3);
}

#[tokio::test]
async fn catch_up_ties_ordered_by_id() {
    let log: Log = Arc::default();
    let (_pool, clock, sched) = setup(
        vec![
            (custom("b_job", 600, 30, false), recording(log.clone())),
            (custom("a_job", 600, 30, false), recording(log.clone())),
        ],
        T0,
    )
    .await;
    advance_ms(&clock, 3 * HOUR);
    let report = sched.tick(TickCause::Timer).await.unwrap();
    let ids: Vec<&str> = report.runs.iter().map(|r| r.job_id.as_str()).collect();
    assert_eq!(ids, vec!["a_job", "b_job"]);
}

#[tokio::test]
async fn not_catch_up_when_on_time() {
    let (_pool, clock, sched) = setup(vec![(DEMO_CHECK, ok())], T0).await;
    let mut runs = Vec::new();
    let r = sched.tick(TickCause::Timer).await.unwrap();
    runs.extend(r.runs);
    // Ticks every 30 s for 16 minutes: no resume is ever detected.
    for _ in 0..32 {
        advance_ms(&clock, 30_000);
        let r = sched.tick(TickCause::Timer).await.unwrap();
        assert_eq!(r.resume, None);
        runs.extend(r.runs);
    }
    assert_eq!(runs.len(), 1);
    let run = &runs[0];
    assert_eq!(run.job_id, "demo_check");
    assert!(run.started_at_ms - run.scheduled_for_ms <= GAP_THRESHOLD_MS);
    assert!(!run.catch_up);
    assert_eq!(sched.last_catch_up_count(), 0);
    assert_eq!(sched.last_resume_ms(), None);
}

#[tokio::test]
async fn catch_up_after_short_sleep_resume() {
    // Clock-gap detection: a 25 minute sleep, demo_check overdue by ~10 min
    // (less than its 15 minute interval) is still a catch-up run (smoke S-8).
    let (_pool, clock, sched) = setup(vec![(DEMO_CHECK, ok())], T0).await;
    assert!(sched.tick(TickCause::Timer).await.unwrap().runs.is_empty());
    advance_ms(&clock, 25 * MIN);
    let report = sched.tick(TickCause::Timer).await.unwrap();
    assert_eq!(report.resume, Some(ResumeCause::ClockGap));
    assert_eq!(report.runs.len(), 1);
    assert_eq!(report.runs[0].job_id, "demo_check");
    assert!(report.runs[0].catch_up);
    assert_eq!(report.catch_up_count, 1);

    // Same with an OS power-resume event.
    let (_pool, clock, sched) = setup(vec![(DEMO_CHECK, ok())], T0).await;
    sched.tick(TickCause::Timer).await.unwrap();
    advance_ms(&clock, 25 * MIN);
    let report = sched.tick(TickCause::PowerResumed).await.unwrap();
    assert_eq!(report.resume, Some(ResumeCause::PowerEvent));
    assert_eq!(report.runs.len(), 1);
    assert!(report.runs[0].catch_up);
}

#[tokio::test]
async fn catch_up_overdue_without_resume() {
    // App was closed: first tick after startup, no previous tick, no power
    // event, demo_check overdue by 2 h.
    let (_pool, clock, sched) = setup(vec![(DEMO_CHECK, ok())], T0).await;
    advance_ms(&clock, 15 * MIN + 2 * HOUR);
    let report = sched.tick(TickCause::Kick).await.unwrap();
    assert_eq!(report.resume, None);
    assert_eq!(report.runs.len(), 1);
    assert!(report.runs[0].catch_up);
    assert_eq!(report.catch_up_count, 1);
    assert_eq!(sched.last_catch_up_count(), 1);
}

#[tokio::test]
async fn power_resume_cause() {
    let (_pool, clock, sched) = setup(vec![(DEMO_CHECK, ok())], T0).await;
    sched.tick(TickCause::Timer).await.unwrap();
    // Regular ticks up to T0 + 14m30s.
    for _ in 0..29 {
        advance_ms(&clock, 30_000);
        sched.tick(TickCause::Timer).await.unwrap();
    }
    assert_eq!(sched.last_resume_ms(), None);

    // A short sleep below the gap threshold, then a power-resume event.
    advance_ms(&clock, 40_000);
    let now = clock.now_ms();
    let report = sched.tick(TickCause::PowerResumed).await.unwrap();
    assert_eq!(report.resume, Some(ResumeCause::PowerEvent));
    assert_eq!(sched.last_resume_ms(), Some(now));
    // Overdue by only 10 s, but a resume was detected in this tick.
    assert_eq!(report.runs.len(), 1);
    assert!(report.runs[0].started_at_ms - report.runs[0].scheduled_for_ms < GAP_THRESHOLD_MS);
    assert!(report.runs[0].catch_up);
    assert_eq!(sched.last_catch_up_count(), 1);
}

// ------------------------------------------------------- crash isolation

#[tokio::test]
async fn panicking_job_is_failed_and_loop_survives() {
    let crashy = custom("crashy", 300, 30, true);
    let (pool, clock, sched) = setup(vec![(HEARTBEAT, ok()), (crashy, panicking())], T0).await;

    let report = sched.tick(TickCause::Timer).await.unwrap();
    assert_eq!(report.runs.len(), 2);
    let crash_run = report.runs.iter().find(|r| r.job_id == "crashy").unwrap();
    assert_eq!(crash_run.status, RunStatus::Failed);
    assert_eq!(crash_run.error.as_deref(), Some("panic"));
    assert!(crash_run.finished_at_ms.is_some());
    let hb = report
        .runs
        .iter()
        .find(|r| r.job_id == "heartbeat")
        .unwrap();
    assert_eq!(hb.status, RunStatus::Ok);
    assert_eq!(consecutive_failures(&pool, "crashy").await, 1);
    assert_eq!(consecutive_failures(&pool, "heartbeat").await, 0);

    // The next tick still runs everything.
    advance_ms(&clock, 5 * MIN);
    let report = sched.tick(TickCause::Timer).await.unwrap();
    assert_eq!(report.runs.len(), 2);
    assert!(
        report
            .runs
            .iter()
            .any(|r| r.job_id == "heartbeat" && r.status == RunStatus::Ok)
    );
    assert_eq!(consecutive_failures(&pool, "crashy").await, 2);

    let last_status: String =
        sqlx::query_scalar("SELECT last_status FROM jobs WHERE id = 'crashy'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(last_status, "Failed");
}

// Real time with a 1 s timeout instead of `start_paused`: with a paused
// clock tokio auto-advances while sqlx waits on its SQLite worker thread,
// which fires the pool's acquire timeout (PoolTimedOut) before any job runs.
#[tokio::test]
async fn timed_out_job() {
    let slow = custom("slow", 900, 1, true);
    let (pool, _clock, sched) = setup(vec![(slow, sleeping(3_600))], T0).await;
    let report = sched.tick(TickCause::Timer).await.unwrap();
    assert_eq!(report.runs.len(), 1);
    assert_eq!(report.runs[0].status, RunStatus::TimedOut);
    assert!(report.runs[0].error.is_some());
    assert_eq!(consecutive_failures(&pool, "slow").await, 1);
    let stored: String = sqlx::query_scalar("SELECT status FROM job_runs WHERE job_id = 'slow'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stored, "TimedOut");
}

#[tokio::test]
async fn failed_job_error_is_truncated_and_success_resets_failures() {
    let flaky = custom("flaky", 300, 30, true);
    let (pool, _clock, sched) = setup(vec![(flaky, failing("x".repeat(2_000)))], T0).await;
    let report = sched.tick(TickCause::Timer).await.unwrap();
    let run = &report.runs[0];
    assert_eq!(run.status, RunStatus::Failed);
    assert_eq!(run.error.as_ref().map(|e| e.chars().count()), Some(500));
    let last_error: String = sqlx::query_scalar("SELECT last_error FROM jobs WHERE id = 'flaky'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(last_error.chars().count(), 500);
    assert_eq!(consecutive_failures(&pool, "flaky").await, 1);

    // A later success (different handler after restart) resets the counter.
    let clock = FakeClock::new(T0 + 10 * MIN, "Europe/Istanbul");
    let sched = scheduler_on(&pool, &clock, vec![(flaky, ok())]).await;
    let report = sched.tick(TickCause::Timer).await.unwrap();
    assert_eq!(report.runs[0].status, RunStatus::Ok);
    assert_eq!(report.runs[0].error, None);
    assert_eq!(consecutive_failures(&pool, "flaky").await, 0);
}

#[tokio::test]
async fn job_without_handler_is_skipped() {
    let (pool, _clock, sched) = setup(vec![(HEARTBEAT, ok())], T0).await;
    sqlx::query(
        "INSERT INTO jobs (id, kind, interval_sec, next_run_at) VALUES ('orphan', 'orphan', 60, ?1)",
    )
    .bind(T0 - HOUR)
    .execute(&pool)
    .await
    .unwrap();
    let report = sched.tick(TickCause::Timer).await.unwrap();
    let ids: Vec<&str> = report.runs.iter().map(|r| r.job_id.as_str()).collect();
    assert_eq!(ids, vec!["heartbeat"]);
    // Not marked failed, slot untouched.
    assert_eq!(consecutive_failures(&pool, "orphan").await, 0);
    assert_eq!(next_run_at(&pool, "orphan").await, T0 - HOUR);
}

// ------------------------------------------------------------------ pause

#[tokio::test]
async fn paused_skips_pausable() {
    let (pool, clock, sched) = setup(vec![(HEARTBEAT, ok()), (DEMO_CHECK, ok())], T0).await;
    advance_ms(&clock, 16 * MIN);

    pause::set(&pool, PauseChoice::Indefinite, clock.as_ref())
        .await
        .unwrap();
    let report = sched.tick(TickCause::Timer).await.unwrap();
    let ids: Vec<&str> = report.runs.iter().map(|r| r.job_id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["heartbeat"],
        "heartbeat runs, demo_check is skipped"
    );
    assert!(!report.pause_expired);
    // The skipped job keeps its slot and runs as soon as the pause ends.
    assert_eq!(next_run_at(&pool, "demo_check").await, T0 + 15 * MIN);

    // Replace with a one-hour pause and let it expire.
    pause::clear(&pool).await.unwrap();
    pause::set(&pool, PauseChoice::OneHour, clock.as_ref())
        .await
        .unwrap();
    advance_ms(&clock, 30_000);
    let report = sched.tick(TickCause::Timer).await.unwrap();
    assert!(report.runs.iter().all(|r| r.job_id != "demo_check"));
    assert!(!report.pause_expired);

    advance_ms(&clock, HOUR);
    let report = sched.tick(TickCause::Timer).await.unwrap();
    assert!(report.pause_expired);
    assert!(report.runs.iter().any(|r| r.job_id == "demo_check"));
    assert_eq!(pause::current(&pool, clock.now_ms()).await.unwrap(), None);

    // Expiry is reported once.
    advance_ms(&clock, 30_000);
    let report = sched.tick(TickCause::Timer).await.unwrap();
    assert!(!report.pause_expired);
}

#[tokio::test]
async fn paused_update_check_still_runs() {
    let (pool, clock, sched) = setup(
        vec![(HEARTBEAT, ok()), (UPDATE_CHECK, ok()), (DEMO_CHECK, ok())],
        T0,
    )
    .await;
    advance_ms(&clock, 20 * MIN);
    pause::set(&pool, PauseChoice::UntilTomorrow, clock.as_ref())
        .await
        .unwrap();
    let report = sched.tick(TickCause::Timer).await.unwrap();
    let mut ids: Vec<&str> = report.runs.iter().map(|r| r.job_id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, vec!["heartbeat", "update_check"]);
}

// ------------------------------------------------------------ ensure_jobs

#[tokio::test]
async fn ensure_jobs_idempotent() {
    let (pool, clock, sched) = setup(vec![(HEARTBEAT, ok()), (DEMO_CHECK, ok())], T0).await;
    assert_eq!(next_run_at(&pool, "demo_check").await, T0 + 900_000);

    advance_ms(&clock, MIN);
    sched.ensure_jobs().await.unwrap();
    sched.ensure_jobs().await.unwrap();
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM jobs").await, 2);
    assert_eq!(next_run_at(&pool, "demo_check").await, T0 + 900_000);

    let (pausable, kind): (bool, String) =
        sqlx::query_as("SELECT pausable, kind FROM jobs WHERE id = 'heartbeat'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!pausable);
    assert_eq!(kind, "heartbeat");
}

#[tokio::test]
async fn ensure_jobs_startup_due() {
    let (pool, clock, sched) = setup(vec![(HEARTBEAT, ok()), (UPDATE_CHECK, ok())], T0).await;
    assert_eq!(next_run_at(&pool, "heartbeat").await, T0);
    assert_eq!(next_run_at(&pool, "update_check").await, T0);

    let report = sched.tick(TickCause::Kick).await.unwrap();
    assert_eq!(report.runs.len(), 2);
    assert_eq!(next_run_at(&pool, "heartbeat").await, T0 + 300_000);
    assert_eq!(next_run_at(&pool, "update_check").await, T0 + 21_600_000);

    // App restarts one minute later: startup jobs are due again right away.
    advance_ms(&clock, MIN);
    let restarted =
        scheduler_on(&pool, &clock, vec![(HEARTBEAT, ok()), (UPDATE_CHECK, ok())]).await;
    assert_eq!(next_run_at(&pool, "heartbeat").await, T0 + MIN);
    assert_eq!(next_run_at(&pool, "update_check").await, T0 + MIN);

    // An already overdue slot is kept (MIN), not pushed forward.
    advance_ms(&clock, HOUR);
    restarted.ensure_jobs().await.unwrap();
    assert_eq!(next_run_at(&pool, "heartbeat").await, T0 + MIN);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM jobs").await, 2);
}

#[tokio::test]
async fn ensure_jobs_fails_interrupted_runs() {
    let (pool, _clock, sched) = setup(vec![(HEARTBEAT, ok())], T0).await;
    sqlx::query(
        "INSERT INTO job_runs (id, job_id, scheduled_for, started_at, status) \
         VALUES ('01STALE', 'heartbeat', ?1, ?1, 'Running')",
    )
    .bind(T0 - HOUR)
    .execute(&pool)
    .await
    .unwrap();
    sched.ensure_jobs().await.unwrap();
    let runs = scheduler::recent_runs(&pool, 10).await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, RunStatus::Failed);
    assert_eq!(runs[0].error.as_deref(), Some("interrupted"));
    assert_eq!(runs[0].finished_at_ms, Some(T0));
}

// --------------------------------------------------------- status queries

#[tokio::test]
async fn last_check_at_and_recent_runs() {
    let (pool, clock, sched) = setup(vec![(HEARTBEAT, ok()), (DEMO_CHECK, ok())], T0).await;
    assert_eq!(scheduler::last_check_at(&pool).await.unwrap(), None);

    sched.tick(TickCause::Timer).await.unwrap();
    assert_eq!(scheduler::last_check_at(&pool).await.unwrap(), Some(T0));

    advance_ms(&clock, 16 * MIN);
    sched.tick(TickCause::Timer).await.unwrap();
    assert_eq!(
        scheduler::last_check_at(&pool).await.unwrap(),
        Some(T0 + 16 * MIN)
    );

    let runs = scheduler::recent_runs(&pool, 10).await.unwrap();
    assert_eq!(runs.len(), 3);
    assert!(runs[0].started_at_ms >= runs[2].started_at_ms);
    assert_eq!(runs[2].job_id, "heartbeat");
    assert_eq!(runs[2].started_at_ms, T0);
    let limited = scheduler::recent_runs(&pool, 2).await.unwrap();
    assert_eq!(limited.len(), 2);
}

#[tokio::test]
async fn health_states() {
    let flaky = custom("flaky", 300, 30, true);
    let (pool, clock, sched) = setup(
        vec![(HEARTBEAT, ok()), (flaky, failing("down".to_owned()))],
        T0,
    )
    .await;

    // Fresh heartbeat.
    sched.tick(TickCause::Timer).await.unwrap();
    assert_eq!(
        scheduler::health(&pool, T0 + MIN, T0 - HOUR).await.unwrap(),
        Health::Ok
    );

    // Heartbeat older than 3 x 300 s while the machine was awake.
    assert_eq!(
        scheduler::health(&pool, T0 + 1_000_000, T0 - HOUR)
            .await
            .unwrap(),
        Health::Error
    );
    // ...but not if the machine just woke up.
    assert_eq!(
        scheduler::health(&pool, T0 + 1_000_000, T0 + 1_000_000 - MIN)
            .await
            .unwrap(),
        Health::Ok
    );

    // Three consecutive failures of a job -> Degraded.
    advance_ms(&clock, 5 * MIN);
    sched.tick(TickCause::Timer).await.unwrap();
    advance_ms(&clock, 5 * MIN);
    sched.tick(TickCause::Timer).await.unwrap();
    assert_eq!(consecutive_failures(&pool, "flaky").await, 3);
    let now = clock.now_ms();
    assert_eq!(
        scheduler::health(&pool, now, T0 - HOUR).await.unwrap(),
        Health::Degraded
    );
}

#[tokio::test]
async fn health_error_without_any_heartbeat() {
    let pool = db::open_memory().await.unwrap();
    assert_eq!(
        scheduler::health(&pool, T0, T0 - HOUR).await.unwrap(),
        Health::Error
    );
    assert_eq!(
        scheduler::health(&pool, T0, T0 - MIN).await.unwrap(),
        Health::Ok
    );
}

// -------------------------------------------------------------- spawn loop

#[tokio::test]
async fn spawn_loop_stops_on_shutdown() {
    let (_pool, _clock, sched) = setup(vec![(HEARTBEAT, ok())], T0).await;
    let sched = Arc::new(sched);

    let (power_tx, power_rx) = mpsc::unbounded_channel();
    let (kick_tx, kick_rx) = mpsc::unbounded_channel();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (report_tx, mut report_rx) = mpsc::unbounded_channel();
    let handle = sched.clone().spawn(SchedulerSignals {
        power_rx,
        kick_rx,
        shutdown_rx,
        report_tx,
    });

    kick_tx.send(()).unwrap();
    let report = tokio::time::timeout(Duration::from_secs(5), report_rx.recv())
        .await
        .expect("a report after a kick")
        .expect("report channel open");
    assert_eq!(report.runs.len(), 1);
    assert_eq!(report.runs[0].job_id, "heartbeat");

    // A suspend event alone does not tick; a resume does.
    power_tx.send(PowerEvent::Suspend).unwrap();
    power_tx.send(PowerEvent::Resumed).unwrap();
    let report = tokio::time::timeout(Duration::from_secs(5), report_rx.recv())
        .await
        .expect("a report after resume")
        .expect("report channel open");
    assert_eq!(report.resume, Some(ResumeCause::PowerEvent));
    assert!(report.runs.is_empty());
    assert_eq!(sched.last_resume_ms(), Some(T0));

    shutdown_tx.send(true).unwrap();
    tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("loop stops on shutdown")
        .expect("loop task did not panic");
}

#[tokio::test]
async fn spawn_loop_survives_dropped_inputs() {
    let (_pool, _clock, sched) = setup(vec![(HEARTBEAT, ok())], T0).await;
    let (power_tx, power_rx) = mpsc::unbounded_channel::<PowerEvent>();
    let (kick_tx, kick_rx) = mpsc::unbounded_channel();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (report_tx, mut report_rx) = mpsc::unbounded_channel();
    let handle = Arc::new(sched).spawn(SchedulerSignals {
        power_rx,
        kick_rx,
        shutdown_rx,
        report_tx,
    });
    // Closing the power channel must not stop or spin the loop.
    drop(power_tx);
    kick_tx.send(()).unwrap();
    let report = tokio::time::timeout(Duration::from_secs(5), report_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(report.runs.len(), 1);
    assert!(!handle.is_finished());

    drop(shutdown_tx);
    tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("dropping the shutdown sender stops the loop")
        .unwrap();
}
