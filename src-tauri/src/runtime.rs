//! Background runtime: the core scheduler running inside the Rust process
//! (never in the webview), fed by OS power events, plus the status publisher
//! (SHELL-06, Pitfall 8).
//!
//! Startup order (plan 01-05 notes): `ensure_jobs()` → `spawn()` → one kick
//! right away, so `run_at_startup` jobs (heartbeat) run now instead of after
//! the first 30 s tick. Every `TickReport` publishes a status snapshot; a
//! 60 s interval also publishes, which refreshes the tray's relative time and
//! runs the health watchdog. No work is ever scheduled with webview timers or
//! by sleeping until a wall-clock time.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use mornfold_core::clock::Clock;
use mornfold_core::platform::PowerEvent;
use mornfold_core::scheduler::{
    DEMO_CHECK, HEARTBEAT, JobContext, JobFuture, JobHandler, Scheduler, SchedulerSignals,
    TickReport,
};
use tauri::{AppHandle, Manager};
use tokio::sync::{mpsc, watch};
use tokio::time::MissedTickBehavior;

use crate::state::{AppState, RuntimeParts};
use crate::status::{self, HEALTH_GRACE_MS};

/// How often the status snapshot is rebuilt without a scheduler tick.
const PUBLISH_INTERVAL: Duration = Duration::from_secs(60);

/// Upper bound for closing the DB on exit.
const SHUTDOWN_DB_TIMEOUT: Duration = Duration::from_secs(5);

/// Set by the first [`shutdown_blocking`] call; later calls do nothing.
static SHUT_DOWN: AtomicBool = AtomicBool::new(false);

/// Receiving ends (and the power sender) handed to [`start`].
pub struct RuntimeInputs {
    power_tx: mpsc::UnboundedSender<PowerEvent>,
    power_rx: mpsc::UnboundedReceiver<PowerEvent>,
    kick_rx: mpsc::UnboundedReceiver<()>,
    shutdown_rx: watch::Receiver<bool>,
}

/// Kept alive for the whole process (`app.manage`).
pub struct RuntimeHandles {
    /// Keeps the power channel open. On Windows the registration owns a
    /// clone; elsewhere nothing sends and only the clock-gap fallback works.
    _power_tx: mpsc::UnboundedSender<PowerEvent>,
}

/// Registers the Phase 1 jobs.
///
/// - `heartbeat`: its successful run IS the "son kontrol" signal.
/// - `demo_check`: a harmless DB round-trip that makes catch-up after sleep
///   visible on the Durum page (ADR 0002).
///
/// Plan 01-16 registers `UPDATE_CHECK` here.
pub fn build_scheduler(pool: sqlx::SqlitePool, clock: Arc<dyn Clock>) -> Scheduler {
    let mut scheduler = Scheduler::new(pool.clone(), clock);

    let heartbeat: JobHandler =
        Arc::new(|_ctx: JobContext| -> JobFuture { Box::pin(async { Ok(()) }) });
    scheduler.register(HEARTBEAT, heartbeat);

    let demo: JobHandler = Arc::new(move |ctx: JobContext| -> JobFuture {
        let pool = pool.clone();
        Box::pin(async move {
            sqlx::query("SELECT 1")
                .execute(&pool)
                .await
                .map_err(|e| e.to_string())?;
            log::info!("örnek kontrol çalıştı (telafi={})", ctx.catch_up);
            Ok(())
        })
    });
    scheduler.register(DEMO_CHECK, demo);

    scheduler
}

/// Creates the scheduler channels: the senders go into `AppState`, the
/// receivers into [`start`].
pub fn channels(scheduler: Arc<Scheduler>) -> (RuntimeParts, RuntimeInputs) {
    let (power_tx, power_rx) = mpsc::unbounded_channel::<PowerEvent>();
    let (kick_tx, kick_rx) = mpsc::unbounded_channel::<()>();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    (
        RuntimeParts {
            kick_tx,
            shutdown_tx,
            scheduler,
        },
        RuntimeInputs {
            power_tx,
            power_rx,
            kick_rx,
            shutdown_rx,
        },
    )
}

/// Starts the scheduler loop, the power registration, the report consumer
/// and the 60 s status publisher. Call after `AppState` is managed.
pub fn start(app: &AppHandle, scheduler: Arc<Scheduler>, inputs: RuntimeInputs) -> RuntimeHandles {
    let RuntimeInputs {
        power_tx,
        power_rx,
        kick_rx,
        shutdown_rx,
    } = inputs;
    let state = app.state::<AppState>();

    #[cfg(windows)]
    match crate::win::power::register(power_tx.clone()) {
        Ok(registration) => {
            *crate::state::lock(&state.power_reg) = Some(registration);
            log::info!("güç bildirimleri kaydedildi");
        }
        Err(e) => {
            log::warn!("güç bildirimleri kaydedilemedi ({e}); saat boşluğu yedeği kullanılacak")
        }
    }

    let (report_tx, mut report_rx) = mpsc::unbounded_channel::<TickReport>();
    let signals = SchedulerSignals {
        power_rx,
        kick_rx,
        shutdown_rx: shutdown_rx.clone(),
        report_tx,
    };
    let kick_tx = state.kick_tx.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = scheduler.ensure_jobs().await {
            log::error!("zamanlayıcı işleri hazırlanamadı: {e}");
        }
        // The loop task runs until shutdown; its handle is not needed.
        drop(scheduler.spawn(signals));
        // First tick now, so the heartbeat runs at startup (no transient
        // health Error before the first 30 s timer).
        let _ = kick_tx.send(());
        log::info!("zamanlayıcı başlatıldı");
    });

    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(report) = report_rx.recv().await {
            on_report(&handle, &report);
            status::publish(&handle).await;
        }
    });

    let handle = app.clone();
    let mut stop = shutdown_rx;
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(PUBLISH_INTERVAL);
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = interval.tick() => status::publish(&handle).await,
                changed = stop.changed() => {
                    if changed.is_err() || *stop.borrow_and_update() {
                        break;
                    }
                }
            }
        }
    });

    RuntimeHandles {
        _power_tx: power_tx,
    }
}

/// Bookkeeping for one tick: a detected resume starts a new awake period and
/// a health grace window.
fn on_report(app: &AppHandle, report: &TickReport) {
    let state = app.state::<AppState>();
    if let Some(cause) = report.resume {
        state.awake_since_ms.store(report.now_ms, Ordering::SeqCst);
        state
            .health_grace_until_ms
            .store(report.now_ms + HEALTH_GRACE_MS, Ordering::SeqCst);
        log::info!(
            "uyanma algılandı ({cause:?}); telafi edilen iş: {}",
            report.catch_up_count
        );
    }
    if report.pause_expired {
        log::info!("duraklatma süresi doldu; kontroller devam ediyor");
    }
}

/// Stops background work and closes the DB. Safe from any thread, including
/// a tokio worker: the close future runs on a fresh `std::thread`, never on
/// the calling thread, and the caller waits at most 5 s. Idempotent.
pub fn shutdown_blocking(app: &AppHandle) {
    if SHUT_DOWN.swap(true, Ordering::SeqCst) {
        return;
    }
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let _ = state.shutdown_tx.send(true);

    #[cfg(windows)]
    drop(crate::state::lock(&state.power_reg).take());

    let pool = state.pool.clone();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    // A fresh OS thread is outside the tokio runtime, so driving the close
    // future there is safe even when this function runs on a runtime worker.
    std::thread::spawn(move || {
        tauri::async_runtime::block_on(mornfold_core::db::close(&pool));
        let _ = done_tx.send(());
    });
    if done_rx.recv_timeout(SHUTDOWN_DB_TIMEOUT).is_err() {
        log::warn!("veritabanı 5 sn içinde kapanmadı; çıkılıyor");
    } else {
        log::info!("veritabanı kapatıldı");
    }
}
