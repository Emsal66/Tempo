//! Status snapshot for the Durum page and the tray (D-06, D-12, SHELL-06).
//!
//! [`build_snapshot`] reads every field from its real source. [`publish`]
//! refreshes the tray and emits [`StatusChanged`]; it runs after every
//! scheduler tick, every 60 s and after pause changes.
//!
//! Resume grace (T-01-13-07): after a sleep the 60 s publisher or a tray
//! hover can run before the scheduler notices the resume, and the stale
//! heartbeat would show a red "Arka plan kontrolleri durdu" for a moment.
//! A snapshot gap above [`SNAPSHOT_GAP_MS`] therefore counts as a resume:
//! `awake_since_ms` moves to now, a kick runs catch-up immediately, and an
//! `Error` health is reported as `Ok` until [`HEALTH_GRACE_MS`] has passed.

use std::sync::atomic::Ordering;

use mornfold_core::notify::store as notify_store;
use mornfold_core::pause;
use mornfold_core::scheduler;
use mornfold_core::state::{Health, StatusSnapshot};
use tauri::{AppHandle, Manager};
use tauri_specta::Event as _;

use crate::error::AppError;
use crate::events::StatusChanged;
use crate::state::{AppState, lock};
use crate::tray;

/// No snapshot for this long although the publisher runs every 60 s means
/// the machine slept.
pub(crate) const SNAPSHOT_GAP_MS: i64 = 120_000;

/// How long an `Error` health is masked after a detected resume: one 60 s
/// publish tick plus one 30 s scheduler tick.
pub(crate) const HEALTH_GRACE_MS: i64 = 90_000;

/// Number of job runs shown on the Durum page.
const RECENT_RUNS: i64 = 20;

/// Whether the time since the last snapshot means the machine slept.
pub(crate) fn gap_detected(now_ms: i64, last_snapshot_ms: i64) -> bool {
    now_ms.saturating_sub(last_snapshot_ms) > SNAPSHOT_GAP_MS
}

/// Reports `Error` as `Ok` while `now_ms` is inside the resume grace window.
/// `Degraded` and `Ok` pass through; after the window a real `Error` shows.
pub(crate) fn mask_error_in_grace(raw: Health, now_ms: i64, grace_until_ms: i64) -> Health {
    if raw == Health::Error && now_ms < grace_until_ms {
        Health::Ok
    } else {
        raw
    }
}

/// Builds a full snapshot from the DB, the scheduler and the shell state.
pub async fn build_snapshot(app: &AppHandle) -> Result<StatusSnapshot, AppError> {
    let state = app.state::<AppState>();
    let now = state.clock.now_ms();

    let last_snapshot = state.last_snapshot_ms.swap(now, Ordering::SeqCst);
    if gap_detected(now, last_snapshot) {
        state.awake_since_ms.store(now, Ordering::SeqCst);
        state
            .health_grace_until_ms
            .store(now + HEALTH_GRACE_MS, Ordering::SeqCst);
        log::info!(
            "durum: {} sn boşluk, uyanma varsayıldı; telafi başlatılıyor",
            (now - last_snapshot) / 1000
        );
        // A closed channel only means the scheduler has stopped (shutdown).
        let _ = state.kick_tx.send(());
    }

    // Read before any await: the guard must not live across one.
    let update = lock(&state.update).clone();
    let pool = &state.pool;
    let awake_since = state.awake_since_ms.load(Ordering::SeqCst);
    let raw_health = scheduler::health(pool, now, awake_since).await?;
    let grace_until = state.health_grace_until_ms.load(Ordering::SeqCst);

    Ok(StatusSnapshot {
        version: app.package_info().version.to_string(),
        last_check_at_ms: scheduler::last_check_at(pool).await?,
        last_resume_at_ms: state.scheduler.last_resume_ms(),
        last_catch_up_count: state.scheduler.last_catch_up_count(),
        health: mask_error_in_grace(raw_health, now, grace_until),
        pause: pause::current(pool, now).await?,
        update,
        vault: state.vault.status(),
        unread: notify_store::unread_count(pool).await?,
        recent_runs: scheduler::recent_runs(pool, RECENT_RUNS).await?,
    })
}

/// Applies `snap` to the tray, then pushes it to the UI (`StatusChanged`).
pub async fn announce(app: &AppHandle, snap: &StatusSnapshot) {
    tray::refresh(app, snap).await;
    if let Err(e) = StatusChanged(snap.clone()).emit(app) {
        log::warn!("durum olayı gönderilemedi: {e}");
    }
}

/// Builds a fresh snapshot and announces it. Errors are logged, never fatal.
pub async fn publish(app: &AppHandle) {
    match build_snapshot(app).await {
        Ok(snap) => announce(app, &snap).await,
        Err(e) => log::warn!("durum oluşturulamadı: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_800_000_000_000;

    #[test]
    fn health_grace_masks_error_inside_window() {
        let grace_until = T + HEALTH_GRACE_MS;
        assert_eq!(
            mask_error_in_grace(Health::Error, grace_until - 1, grace_until),
            Health::Ok
        );
    }

    #[test]
    fn health_grace_expires() {
        let grace_until = T + HEALTH_GRACE_MS;
        assert_eq!(
            mask_error_in_grace(Health::Error, grace_until, grace_until),
            Health::Error
        );
        // No grace ever set (0): a real Error shows.
        assert_eq!(mask_error_in_grace(Health::Error, T, 0), Health::Error);
    }

    #[test]
    fn health_grace_keeps_degraded() {
        let grace_until = T + HEALTH_GRACE_MS;
        assert_eq!(
            mask_error_in_grace(Health::Degraded, T, grace_until),
            Health::Degraded
        );
        assert_eq!(mask_error_in_grace(Health::Ok, T, grace_until), Health::Ok);
    }

    #[test]
    fn health_grace_gap_detection() {
        assert!(!gap_detected(T + 61_000, T));
        assert!(!gap_detected(T + SNAPSHOT_GAP_MS, T));
        assert!(gap_detected(T + 121_000, T));
        // A clock that moved backwards is not a gap.
        assert!(!gap_detected(T - 5_000, T));
    }
}
