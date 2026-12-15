//! Persistent scheduler with "once, in order" catch-up (SHELL-06).
//!
//! Jobs live in the `jobs` table with a wall-clock `next_run_at` (unix ms),
//! so missed runs survive sleep, hibernate and app restarts. A tick loop
//! ([`Scheduler::spawn`]) wakes every [`TICK_INTERVAL`], on power-resume and on
//! explicit kicks, and runs every due job once, sequentially, ordered by
//! `next_run_at`. A job that missed several periods runs exactly once and is
//! rescheduled from *now* (`now + interval`), never from its old slot, so a
//! long sleep never causes a burst.
//!
//! Resume detection has two sources: an OS power event
//! ([`TickCause::PowerResumed`]) and a wall-clock gap between ticks larger
//! than [`GAP_THRESHOLD_MS`] (power callbacks are unreliable on some Modern
//! Standby machines). A run is marked `catch_up` ("telafi") when a resume was
//! detected in the same tick or the job was overdue by more than
//! [`GAP_THRESHOLD_MS`].
//!
//! Each run is isolated in its own task with a timeout: a panicking or hung
//! handler is recorded as `Failed` / `TimedOut` and the loop keeps going.
//! While paused (D-13), pausable jobs are skipped; `heartbeat` and
//! `update_check` keep running.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, watch};

use crate::platform::PowerEvent;
use crate::state::JobRunView;

mod runner;
mod store;

pub use runner::Scheduler;
pub use store::{health, last_check_at, recent_runs};

/// Polling interval of the tick loop. The schedule itself is wall-clock time
/// in the DB; this only bounds how late a due job can start.
pub const TICK_INTERVAL: Duration = Duration::from_secs(30);

/// A wall-clock jump between two ticks larger than this is treated as a
/// resume from sleep. Also the overdue threshold that marks a run as
/// catch-up.
pub const GAP_THRESHOLD_MS: i64 = 90_000;

/// Static definition of a job. Registered in code; persisted in `jobs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobDef {
    /// Stable job id (also the `jobs.kind`).
    pub id: &'static str,
    /// Period between runs, in seconds.
    pub interval_sec: i64,
    /// Maximum run time before the run is recorded as `TimedOut`.
    pub timeout_sec: i64,
    /// Whether "Tümünü duraklat" skips this job.
    pub pausable: bool,
    /// Whether the job is due at every app start.
    pub run_at_startup: bool,
}

/// Liveness job: proves the loop runs and drives "son kontrol: X dk önce".
pub const HEARTBEAT: JobDef = JobDef {
    id: "heartbeat",
    interval_sec: 300,
    timeout_sec: 30,
    pausable: false,
    run_at_startup: true,
};

/// Demo check that makes catch-up visible in the status screen.
pub const DEMO_CHECK: JobDef = JobDef {
    id: "demo_check",
    interval_sec: 900,
    timeout_sec: 60,
    pausable: true,
    run_at_startup: false,
};

/// Auto-update check (plan 01-16): every 6 h and at startup.
pub const UPDATE_CHECK: JobDef = JobDef {
    id: "update_check",
    interval_sec: 21_600,
    timeout_sec: 600,
    pausable: false,
    run_at_startup: true,
};

/// What a handler learns about the run it executes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobContext {
    pub job_id: String,
    /// The `next_run_at` slot this run fulfils (unix ms).
    pub scheduled_for_ms: i64,
    /// Whether this run is a coalesced catch-up ("telafi") run.
    pub catch_up: bool,
}

/// Future returned by a job handler. `Err(message)` records a failed run.
pub type JobFuture = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

/// A job handler. Handlers capture what they need; the scheduler never hands
/// them secrets or the DB pool.
pub type JobHandler = Arc<dyn Fn(JobContext) -> JobFuture + Send + Sync>;

/// Why a tick happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickCause {
    /// Regular polling interval elapsed.
    Timer,
    /// The OS reported a resume from sleep/hibernate.
    PowerResumed,
    /// Explicit request (startup, settings change, "Devam et").
    Kick,
}

/// How a resume from sleep was detected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeCause {
    /// OS power notification.
    PowerEvent,
    /// Wall-clock gap between ticks above [`GAP_THRESHOLD_MS`].
    ClockGap,
}

/// Result of one tick, forwarded to the shell (status screen, tray).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TickReport {
    pub now_ms: i64,
    pub resume: Option<ResumeCause>,
    /// An expired pause was cleared during this tick.
    pub pause_expired: bool,
    /// Runs executed in this tick, in execution order.
    pub runs: Vec<JobRunView>,
    /// Number of `runs` marked as catch-up.
    pub catch_up_count: u32,
}

/// Channels that drive [`Scheduler::spawn`].
pub struct SchedulerSignals {
    pub power_rx: mpsc::UnboundedReceiver<PowerEvent>,
    pub kick_rx: mpsc::UnboundedReceiver<()>,
    /// Set to `true` to stop the loop. Dropping the sender also stops it.
    pub shutdown_rx: watch::Receiver<bool>,
    pub report_tx: mpsc::UnboundedSender<TickReport>,
}
