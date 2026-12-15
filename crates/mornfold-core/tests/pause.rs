//! Pause model tests (plan 01-05, D-13).

use jiff::Zoned;
use mornfold_core::clock::{Clock, FakeClock};
use mornfold_core::state::{PauseChoice, PauseState};
use mornfold_core::{db, pause, settings};

fn zoned(s: &str) -> Zoned {
    s.parse::<Zoned>()
        .unwrap_or_else(|e| panic!("bad zoned {s}: {e}"))
}

fn ms(s: &str) -> i64 {
    zoned(s).timestamp().as_millisecond()
}

#[test]
fn pause_one_hour_is_now_plus_sixty_minutes() {
    let now = zoned("2026-10-18T14:20[Europe/Istanbul]");
    let state = pause::resolve(PauseChoice::OneHour, &now).unwrap();
    assert_eq!(state.kind, PauseChoice::OneHour);
    assert_eq!(state.since_ms, now.timestamp().as_millisecond());
    assert_eq!(state.until_ms, Some(state.since_ms + 3_600_000));
}

#[test]
fn pause_until_tomorrow_is_next_local_midnight() {
    let now = zoned("2026-10-18T14:20[Europe/Istanbul]");
    let state = pause::resolve(PauseChoice::UntilTomorrow, &now).unwrap();
    assert_eq!(state.kind, PauseChoice::UntilTomorrow);
    assert_eq!(state.since_ms, now.timestamp().as_millisecond());
    assert_eq!(
        state.until_ms,
        Some(ms("2026-10-19T00:00[Europe/Istanbul]"))
    );
}

#[test]
fn pause_until_tomorrow_across_dst_change_day() {
    // 2026-03-29 is the spring-forward day in Europe/Berlin (02:00 -> 03:00).
    let now = zoned("2026-03-28T23:30[Europe/Berlin]");
    let state = pause::resolve(PauseChoice::UntilTomorrow, &now).unwrap();
    let until = state.until_ms.expect("until tomorrow has an end");
    assert_eq!(until, ms("2026-03-29T00:00[Europe/Berlin]"));
    assert_eq!(until - state.since_ms, 30 * 60 * 1000);
}

#[test]
fn pause_until_tomorrow_late_evening_before_fall_back() {
    // 2026-10-25 is the fall-back day in Europe/Berlin; midnight still exists once.
    let now = zoned("2026-10-24T22:00[Europe/Berlin]");
    let state = pause::resolve(PauseChoice::UntilTomorrow, &now).unwrap();
    assert_eq!(state.until_ms, Some(ms("2026-10-25T00:00[Europe/Berlin]")));
    assert_eq!(state.until_ms.unwrap() - state.since_ms, 2 * 3_600_000);
}

#[test]
fn pause_indefinite_has_no_end_and_is_always_active() {
    let now = zoned("2026-10-18T14:20[Europe/Istanbul]");
    let state = pause::resolve(PauseChoice::Indefinite, &now).unwrap();
    assert_eq!(state.kind, PauseChoice::Indefinite);
    assert_eq!(state.until_ms, None);
    assert!(pause::is_active(&state, state.since_ms));
    assert!(pause::is_active(&state, state.since_ms + 365 * 86_400_000));
    assert!(pause::is_active(&state, i64::MAX));
}

#[test]
fn pause_is_active_until_exclusive_end() {
    let state = PauseState {
        kind: PauseChoice::OneHour,
        since_ms: 1_000,
        until_ms: Some(5_000),
    };
    assert!(pause::is_active(&state, 1_000));
    assert!(pause::is_active(&state, 4_999));
    assert!(!pause::is_active(&state, 5_000));
    assert!(!pause::is_active(&state, 6_000));
}

#[tokio::test]
async fn pause_set_then_current_returns_state_until_expiry() {
    let pool = db::open_memory().await.unwrap();
    let start = ms("2026-10-18T14:20[Europe/Istanbul]");
    let clock = FakeClock::new(start, "Europe/Istanbul");

    let state = pause::set(&pool, PauseChoice::OneHour, clock.as_ref())
        .await
        .unwrap();
    assert_eq!(state.since_ms, start);
    assert_eq!(state.until_ms, Some(start + 3_600_000));

    // Persisted under KEY_PAUSE.
    let stored: Option<PauseState> = settings::get(&pool, settings::KEY_PAUSE).await.unwrap();
    assert_eq!(stored.as_ref(), Some(&state));

    // Still active one minute before the end.
    let cur = pause::current(&pool, start + 3_540_000).await.unwrap();
    assert_eq!(cur, Some(state.clone()));

    // At the end: expired, returns None and deletes the row.
    let cur = pause::current(&pool, start + 3_600_000).await.unwrap();
    assert_eq!(cur, None);
    let stored: Option<PauseState> = settings::get(&pool, settings::KEY_PAUSE).await.unwrap();
    assert_eq!(stored, None);
}

#[tokio::test]
async fn pause_set_uses_clock_time_zone_for_until_tomorrow() {
    let pool = db::open_memory().await.unwrap();
    let start = ms("2026-03-28T23:30[Europe/Berlin]");
    let clock = FakeClock::new(start, "Europe/Berlin");
    assert_eq!(clock.now_ms(), start);

    let state = pause::set(&pool, PauseChoice::UntilTomorrow, clock.as_ref())
        .await
        .unwrap();
    assert_eq!(state.until_ms, Some(ms("2026-03-29T00:00[Europe/Berlin]")));
}

#[tokio::test]
async fn pause_indefinite_persists_and_never_expires() {
    let pool = db::open_memory().await.unwrap();
    let clock = FakeClock::new(1_700_000_000_000, "Europe/Istanbul");
    let state = pause::set(&pool, PauseChoice::Indefinite, clock.as_ref())
        .await
        .unwrap();
    let cur = pause::current(&pool, 1_700_000_000_000 + 30 * 86_400_000)
        .await
        .unwrap();
    assert_eq!(cur, Some(state));
}

#[tokio::test]
async fn pause_clear_removes_row() {
    let pool = db::open_memory().await.unwrap();
    let clock = FakeClock::new(1_700_000_000_000, "Europe/Istanbul");
    pause::set(&pool, PauseChoice::Indefinite, clock.as_ref())
        .await
        .unwrap();
    pause::clear(&pool).await.unwrap();
    assert_eq!(pause::current(&pool, clock.now_ms()).await.unwrap(), None);
    let stored: Option<PauseState> = settings::get(&pool, settings::KEY_PAUSE).await.unwrap();
    assert_eq!(stored, None);

    // Clearing again is not an error.
    pause::clear(&pool).await.unwrap();
}

#[tokio::test]
async fn pause_current_is_none_when_never_paused() {
    let pool = db::open_memory().await.unwrap();
    assert_eq!(pause::current(&pool, 0).await.unwrap(), None);
}
