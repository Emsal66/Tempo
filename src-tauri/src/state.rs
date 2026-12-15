//! Shell state managed by Tauri (`app.manage(AppState { .. })`).
//!
//! Later shell plans (01-14 toasts, 01-16 updater) extend this struct; the
//! fields below are a stable contract.

use std::sync::atomic::{AtomicBool, AtomicI64};
use std::sync::{Arc, Mutex, MutexGuard};

use mornfold_core::clock::Clock;
use mornfold_core::scheduler::Scheduler;
use mornfold_core::startup::StartupArgs;
use mornfold_core::state::UpdateState;
use mornfold_core::vault::{ProviderTester, Vault};
use tokio::sync::{mpsc, watch};

use crate::events::Navigate;

/// Process-wide shell state.
pub struct AppState {
    /// The app database (WAL, migrated at startup).
    pub pool: sqlx::SqlitePool,
    /// Wall clock shared with core services.
    pub clock: Arc<dyn Clock>,
    /// How this process was launched (`--minimized`, cold-start deep link).
    pub startup: StartupArgs,
    /// Set once the UI has rendered and called the `ui_ready` command.
    pub ui_ready: AtomicBool,
    /// Whether `ui_ready` should reveal the window (false for `--minimized`).
    /// Swapped to false the first time it is consumed.
    pub show_on_ready: AtomicBool,
    /// Wall-clock ms of the last main-window blur (tray toggle rule).
    pub last_blur_ms: AtomicI64,
    /// The secret vault (plan 01-12). Commands use only its write-only API.
    pub vault: Arc<Vault>,
    /// The single core key tester (one HTTP client, fixed provider hosts).
    pub tester: Arc<ProviderTester>,
    /// Auto-update state (plan 01-16 drives it; `Idle` until then).
    pub update: Mutex<UpdateState>,
    /// Asks the scheduler for an immediate tick (startup, pause changes,
    /// detected resume).
    pub kick_tx: mpsc::UnboundedSender<()>,
    /// `true` stops the scheduler loop and the status publisher.
    pub shutdown_tx: watch::Sender<bool>,
    /// The background scheduler (runs in the Rust process, never the UI).
    pub scheduler: Arc<Scheduler>,
    /// Start of the current awake period (process start, moved forward on
    /// every detected resume). Sleep time never counts against health.
    pub awake_since_ms: AtomicI64,
    /// Suspend/resume registration; dropped on shutdown (unregisters).
    #[cfg(windows)]
    pub power_reg: Mutex<Option<crate::win::power::PowerRegistration>>,
    /// Wall-clock ms of the last status snapshot (resume-gap fallback).
    pub last_snapshot_ms: AtomicI64,
    /// Until this wall-clock ms a health `Error` is reported as `Ok`, so a
    /// wake from sleep never flashes the red state (0 = no grace).
    pub health_grace_until_ms: AtomicI64,
    /// Navigation requested by a toast before the UI was ready (cold
    /// start); `ui_ready` returns and clears it. Guarded together with the
    /// `ui_ready` flag so a request is never lost between the two.
    pub pending_nav: Mutex<Option<Navigate>>,
}

/// Background-runtime pieces created in `setup` before the state exists.
pub struct RuntimeParts {
    pub kick_tx: mpsc::UnboundedSender<()>,
    pub shutdown_tx: watch::Sender<bool>,
    pub scheduler: Arc<Scheduler>,
}

impl AppState {
    /// Builds the initial state for a freshly started process.
    pub fn new(
        pool: sqlx::SqlitePool,
        clock: Arc<dyn Clock>,
        startup: StartupArgs,
        vault: Arc<Vault>,
        tester: Arc<ProviderTester>,
        runtime: RuntimeParts,
    ) -> Self {
        let show = !startup.minimized;
        let started_ms = clock.now_ms();
        AppState {
            pool,
            clock,
            startup,
            ui_ready: AtomicBool::new(false),
            show_on_ready: AtomicBool::new(show),
            last_blur_ms: AtomicI64::new(0),
            vault,
            tester,
            update: Mutex::new(UpdateState::Idle),
            kick_tx: runtime.kick_tx,
            shutdown_tx: runtime.shutdown_tx,
            scheduler: runtime.scheduler,
            awake_since_ms: AtomicI64::new(started_ms),
            #[cfg(windows)]
            power_reg: Mutex::new(None),
            last_snapshot_ms: AtomicI64::new(started_ms),
            health_grace_until_ms: AtomicI64::new(0),
            pending_nav: Mutex::new(None),
        }
    }
}

/// Locks `mutex`, recovering the data if a previous holder panicked (the
/// guarded values are plain state, always valid).
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
