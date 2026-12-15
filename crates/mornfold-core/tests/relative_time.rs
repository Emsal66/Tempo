//! "son kontrol: X dk önce" and pause labels (plan 01-08, SHELL-06, D-13).

use mornfold_core::clock::{Clock, FakeClock};
use mornfold_core::i18n::Catalog;
use mornfold_core::relative_time::{last_check_label, pause_label};
use mornfold_core::state::{PauseChoice, PauseState};

const SEC: i64 = 1_000;
const MIN: i64 = 60 * SEC;
const HOUR: i64 = 60 * MIN;

/// 2026-10-18T14:20:00+03:00 (Europe/Istanbul).
fn now_zoned() -> jiff::Zoned {
    "2026-10-18T14:20:00+03:00[Europe/Istanbul]"
        .parse()
        .expect("valid zoned")
}

fn at(s: &str) -> i64 {
    s.parse::<jiff::Zoned>()
        .expect("valid zoned")
        .timestamp()
        .as_millisecond()
}

#[test]
fn relative_time_labels() {
    let cat = Catalog::turkish();
    let clock = FakeClock::new(now_zoned().timestamp().as_millisecond(), "Europe/Istanbul");
    let now = clock.now_ms();

    assert_eq!(last_check_label(None, now, cat), "son kontrol: henüz yok");
    assert_eq!(
        last_check_label(Some(now), now, cat),
        "son kontrol: az önce"
    );
    assert_eq!(
        last_check_label(Some(now - 59 * SEC), now, cat),
        "son kontrol: az önce"
    );
    assert_eq!(
        last_check_label(Some(now - 60 * SEC), now, cat),
        "son kontrol: 1 dk önce"
    );
    assert_eq!(
        last_check_label(Some(now - 59 * MIN), now, cat),
        "son kontrol: 59 dk önce"
    );
    assert_eq!(
        last_check_label(Some(now - 60 * MIN), now, cat),
        "son kontrol: 1 sa önce"
    );
    assert_eq!(
        last_check_label(Some(now - 23 * HOUR - 59 * MIN), now, cat),
        "son kontrol: 23 sa önce"
    );
    assert_eq!(
        last_check_label(Some(now - 25 * HOUR), now, cat),
        "son kontrol: 1 gün önce"
    );
    assert_eq!(
        last_check_label(Some(now - 72 * HOUR), now, cat),
        "son kontrol: 3 gün önce"
    );
    // Clock skew: a last check "in the future" reads as just now.
    assert_eq!(
        last_check_label(Some(now + 5 * MIN), now, cat),
        "son kontrol: az önce"
    );
}

#[test]
fn relative_time_pause_label() {
    let cat = Catalog::turkish();
    let now = now_zoned();

    let today = PauseState {
        kind: PauseChoice::OneHour,
        since_ms: at("2026-10-18T14:20:00+03:00[Europe/Istanbul]") - 40 * MIN,
        until_ms: Some(at("2026-10-18T15:20:00+03:00[Europe/Istanbul]")),
    };
    assert_eq!(
        pause_label(&today, &now, cat),
        "Duraklatıldı · devam: bugün 15:20"
    );

    let tomorrow = PauseState {
        kind: PauseChoice::UntilTomorrow,
        since_ms: now.timestamp().as_millisecond(),
        until_ms: Some(at("2026-10-19T00:00:00+03:00[Europe/Istanbul]")),
    };
    assert_eq!(
        pause_label(&tomorrow, &now, cat),
        "Duraklatıldı · devam: yarın 00:00"
    );

    let later = PauseState {
        kind: PauseChoice::OneHour,
        since_ms: now.timestamp().as_millisecond(),
        until_ms: Some(at("2026-10-20T09:05:00+03:00[Europe/Istanbul]")),
    };
    assert_eq!(
        pause_label(&later, &now, cat),
        "Duraklatıldı · devam: 20.10.2026 09:05"
    );

    let indefinite = PauseState {
        kind: PauseChoice::Indefinite,
        since_ms: now.timestamp().as_millisecond(),
        until_ms: None,
    };
    assert_eq!(
        pause_label(&indefinite, &now, cat),
        "Duraklatıldı · siz açana kadar"
    );
}

#[test]
fn relative_time_pause_label_uses_local_calendar_date() {
    // 23:30 UTC on 18 Oct is already 02:30 on 19 Oct in Istanbul: the label
    // must compare dates in `now`'s zone, not in UTC.
    let cat = Catalog::turkish();
    let now = now_zoned();
    let state = PauseState {
        kind: PauseChoice::OneHour,
        since_ms: now.timestamp().as_millisecond(),
        until_ms: Some(at("2026-10-18T23:30:00+00:00[UTC]")),
    };
    assert_eq!(
        pause_label(&state, &now, cat),
        "Duraklatıldı · devam: yarın 02:30"
    );
}
