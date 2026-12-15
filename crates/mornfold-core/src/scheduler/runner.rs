//! The tick: gap detection, pause check, due jobs run once and in order.
//!
//! Due jobs come from `store::due_jobs` (`... ORDER BY next_run_at, id`) and
//! each finished run is written back with `UPDATE jobs SET ... next_run_at =
//! now + interval` (`store::finish_job`). All SQL lives in `store.rs`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sqlx::SqlitePool;
use tokio::task::JoinHandle;

use super::store::{self, DueJob};
use super::{
    GAP_THRESHOLD_MS, JobContext, JobDef, JobHandler, ResumeCause, SchedulerSignals, TICK_INTERVAL,
    TickCause, TickReport,
};
use crate::clock::Clock;
use crate::error::CoreError;
use crate::pause;
use crate::platform::PowerEvent;
use crate::settings::{self, KEY_PAUSE};
use crate::state::{JobRunView, RunStatus};

/// Maximum stored length (in characters) of a job error message.
const MAX_ERROR_CHARS: usize = 500;

/// Persistent job scheduler. See the module docs of [`crate::scheduler`].
pub struct Scheduler {
    pool: SqlitePool,
    clock: Arc<dyn Clock>,
    defs: Vec<JobDef>,
    handlers: HashMap<&'static str, JobHandler>,
    /// Serializes ticks (spawn loop and direct calls).
    tick_lock: tokio::sync::Mutex<()>,
    last_tick_ms: Mutex<Option<i64>>,
    last_resume_ms: Mutex<Option<i64>>,
    last_catch_up_count: AtomicU32,
    ids: Mutex<ulid::Generator>,
}

impl Scheduler {
    /// Creates a scheduler over a migrated pool.
    pub fn new(pool: SqlitePool, clock: Arc<dyn Clock>) -> Self {
        Scheduler {
            pool,
            clock,
            defs: Vec::new(),
            handlers: HashMap::new(),
            tick_lock: tokio::sync::Mutex::new(()),
            last_tick_ms: Mutex::new(None),
            last_resume_ms: Mutex::new(None),
            last_catch_up_count: AtomicU32::new(0),
            ids: Mutex::new(ulid::Generator::new()),
        }
    }

    /// Registers a job definition and its handler. Registering the same id
    /// again replaces the earlier definition.
    pub fn register(&mut self, def: JobDef, handler: JobHandler) {
        self.defs.retain(|d| d.id != def.id);
        self.defs.push(def);
        self.handlers.insert(def.id, handler);
    }

    /// Persists every registered job (idempotent) and closes out runs left
    /// `Running` by a previous process.
    ///
    /// - New jobs: `next_run_at = now` for `run_at_startup` jobs, otherwise
    ///   `now + interval`.
    /// - Existing jobs keep their slot; `run_at_startup` jobs become due now
    ///   unless already due earlier (`MIN(next_run_at, now)`).
    pub async fn ensure_jobs(&self) -> Result<(), CoreError> {
        let now = self.clock.now_ms();
        let interrupted = store::fail_interrupted_runs(&self.pool, now).await?;
        if interrupted > 0 {
            tracing::warn!(count = interrupted, "marked interrupted job runs as failed");
        }
        for def in &self.defs {
            let first = if def.run_at_startup {
                now
            } else {
                now + def.interval_sec * 1000
            };
            store::upsert_job(&self.pool, def, first).await?;
            if def.run_at_startup {
                store::make_due_by(&self.pool, def.id, now).await?;
            }
        }
        Ok(())
    }

    /// Wall-clock time of the last detected resume, if any.
    pub fn last_resume_ms(&self) -> Option<i64> {
        *lock(&self.last_resume_ms)
    }

    /// Number of catch-up runs in the most recent tick that had a resume or
    /// catch-up runs ("Kaçırılan kontroller: N iş"). Ordinary ticks do not
    /// reset it.
    pub fn last_catch_up_count(&self) -> u32 {
        self.last_catch_up_count.load(Ordering::SeqCst)
    }

    /// Runs one scheduling pass.
    pub async fn tick(&self, cause: TickCause) -> Result<TickReport, CoreError> {
        let _guard = self.tick_lock.lock().await;
        let now_ms = self.clock.now_ms();

        // Resume detection runs before any job.
        let previous_tick = lock(&self.last_tick_ms).replace(now_ms);
        let resume = if cause == TickCause::PowerResumed {
            Some(ResumeCause::PowerEvent)
        } else if previous_tick.is_some_and(|prev| now_ms - prev > GAP_THRESHOLD_MS) {
            Some(ResumeCause::ClockGap)
        } else {
            None
        };
        if let Some(r) = resume {
            *lock(&self.last_resume_ms) = Some(now_ms);
            tracing::info!(cause = ?r, gap_from_ms = ?previous_tick, now_ms, "resume detected");
        }

        let result = self.run_due(now_ms, resume).await;

        // Long-running jobs must not look like a clock gap on the next tick.
        *lock(&self.last_tick_ms) = Some(self.clock.now_ms().max(now_ms));

        let (pause_expired, runs) = result?;
        let catch_up_count =
            u32::try_from(runs.iter().filter(|r| r.catch_up).count()).unwrap_or(u32::MAX);
        if resume.is_some() || catch_up_count > 0 {
            self.last_catch_up_count
                .store(catch_up_count, Ordering::SeqCst);
        }

        Ok(TickReport {
            now_ms,
            resume,
            pause_expired,
            runs,
            catch_up_count,
        })
    }

    async fn run_due(
        &self,
        now_ms: i64,
        resume: Option<ResumeCause>,
    ) -> Result<(bool, Vec<JobRunView>), CoreError> {
        let (paused, pause_expired) = self.pause_state(now_ms).await?;

        let due = store::due_jobs(&self.pool, now_ms).await?;
        let mut runs = Vec::with_capacity(due.len());
        // Sequential on purpose: "sırayla", oldest slot first.
        for job in due {
            if paused && job.pausable {
                continue;
            }
            let Some(handler) = self.handlers.get(job.id.as_str()).cloned() else {
                tracing::warn!(job = %job.id, "due job has no registered handler; skipped");
                continue;
            };
            let catch_up = resume.is_some() || now_ms - job.next_run_at > GAP_THRESHOLD_MS;
            runs.push(self.run_one(&job, handler, now_ms, catch_up).await?);
        }
        Ok((pause_expired, runs))
    }

    /// Returns `(paused, pause_expired)`. Consults [`pause::current`], which
    /// clears an expired pause. A corrupt stored pause is cleared so it can
    /// never stop the heartbeat.
    async fn pause_state(&self, now_ms: i64) -> Result<(bool, bool), CoreError> {
        let had_pause = settings::get::<serde_json::Value>(&self.pool, KEY_PAUSE)
            .await?
            .is_some();
        match pause::current(&self.pool, now_ms).await {
            Ok(Some(_)) => Ok((true, false)),
            Ok(None) => Ok((false, had_pause)),
            Err(CoreError::Serde(e)) => {
                tracing::warn!(error = %e, "stored pause is unreadable; clearing it");
                pause::clear(&self.pool).await?;
                Ok((false, had_pause))
            }
            Err(e) => Err(e),
        }
    }

    async fn run_one(
        &self,
        job: &DueJob,
        handler: JobHandler,
        now_ms: i64,
        catch_up: bool,
    ) -> Result<JobRunView, CoreError> {
        let mut run = JobRunView {
            id: self.next_id(),
            job_id: job.id.clone(),
            scheduled_for_ms: job.next_run_at,
            started_at_ms: self.clock.now_ms(),
            finished_at_ms: None,
            status: RunStatus::Running,
            catch_up,
            error: None,
        };
        store::insert_run(&self.pool, &run).await?;

        let ctx = JobContext {
            job_id: job.id.clone(),
            scheduled_for_ms: job.next_run_at,
            catch_up,
        };
        let timeout = Duration::from_secs(u64::try_from(job.timeout_sec.max(1)).unwrap_or(1));
        // The handler is invoked inside the task so even a panic while
        // building its future is isolated.
        let task = tokio::spawn(async move { tokio::time::timeout(timeout, handler(ctx)).await });

        let (status, error) = match task.await {
            Ok(Ok(Ok(()))) => (RunStatus::Ok, None),
            Ok(Ok(Err(msg))) => (RunStatus::Failed, Some(truncate(&msg))),
            Ok(Err(_elapsed)) => (
                RunStatus::TimedOut,
                Some(format!("timeout after {} s", job.timeout_sec)),
            ),
            Err(e) if e.is_panic() => (RunStatus::Failed, Some("panic".to_owned())),
            Err(_) => (RunStatus::Failed, Some("cancelled".to_owned())),
        };
        if status != RunStatus::Ok {
            tracing::warn!(job = %job.id, status = ?status, error = ?error, "job run failed");
        }

        run.status = status;
        run.error = error;
        run.finished_at_ms = Some(self.clock.now_ms());
        store::finish_run(&self.pool, &run).await?;

        let failures = if status == RunStatus::Ok {
            0
        } else {
            job.consecutive_failures + 1
        };
        // From the tick time, never from the old slot: no burst after sleep.
        let next = now_ms + job.interval_sec * 1000;
        store::finish_job(
            &self.pool,
            &job.id,
            run.finished_at_ms.unwrap_or(now_ms),
            status,
            run.error.as_deref(),
            failures,
            next,
        )
        .await?;
        Ok(run)
    }

    fn next_id(&self) -> String {
        let mut generator = lock(&self.ids);
        match generator.generate() {
            Ok(id) => id.to_string(),
            Err(_) => ulid::Ulid::generate().to_string(),
        }
    }

    /// Starts the tick loop. It does not tick before the first signal or
    /// [`TICK_INTERVAL`]; the runtime sends an initial kick right after
    /// spawning so startup jobs run immediately.
    ///
    /// The loop never exits on a tick error or panic; it stops when
    /// `shutdown_rx` becomes `true` or its sender is dropped. A tick in
    /// progress at shutdown is aborted (its run is closed out as
    /// "interrupted" by the next [`Scheduler::ensure_jobs`]).
    pub fn spawn(self: Arc<Self>, signals: SchedulerSignals) -> JoinHandle<()> {
        let SchedulerSignals {
            mut power_rx,
            mut kick_rx,
            mut shutdown_rx,
            report_tx,
        } = signals;

        tokio::spawn(async move {
            let mut power_open = true;
            let mut kick_open = true;
            loop {
                if *shutdown_rx.borrow_and_update() {
                    break;
                }
                let cause = tokio::select! {
                    changed = shutdown_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        continue;
                    }
                    event = power_rx.recv(), if power_open => match event {
                        Some(PowerEvent::Resumed) => TickCause::PowerResumed,
                        Some(PowerEvent::Suspend) => {
                            tracing::info!("system suspending");
                            continue;
                        }
                        None => {
                            power_open = false;
                            continue;
                        }
                    },
                    kick = kick_rx.recv(), if kick_open => match kick {
                        Some(()) => TickCause::Kick,
                        None => {
                            kick_open = false;
                            continue;
                        }
                    },
                    () = tokio::time::sleep(TICK_INTERVAL) => TickCause::Timer,
                };

                let this = Arc::clone(&self);
                let mut tick = tokio::spawn(async move { this.tick(cause).await });
                let outcome = loop {
                    tokio::select! {
                        res = &mut tick => break Some(res),
                        changed = shutdown_rx.changed() => {
                            if changed.is_err() || *shutdown_rx.borrow_and_update() {
                                tick.abort();
                                break None;
                            }
                        }
                    }
                };
                match outcome {
                    None => break,
                    Some(Ok(Ok(report))) => {
                        // A closed report channel only means nobody listens.
                        let _ = report_tx.send(report);
                    }
                    Some(Ok(Err(e))) => tracing::error!(error = %e, "scheduler tick failed"),
                    Some(Err(e)) => tracing::error!(error = %e, "scheduler tick panicked"),
                }
            }
            tracing::info!("scheduler loop stopped");
        })
    }
}

fn truncate(msg: &str) -> String {
    msg.chars().take(MAX_ERROR_CHARS).collect()
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
