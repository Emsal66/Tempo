//! Pause-all with durations (D-13).
//!
//! The active pause is stored as JSON of [`PauseState`] under
//! [`settings::KEY_PAUSE`]. Expiry is never driven by a timer: the scheduler
//! calls [`current`] on every tick, which deletes an expired pause and reports
//! it as gone. That keeps expiry correct across sleep/hibernate.
//!
//! Durations:
//! - "1 saat" ([`PauseChoice::OneHour`]): now + 60 minutes.
//! - "Yarına kadar" ([`PauseChoice::UntilTomorrow`]): the next local midnight
//!   in the clock's time zone, computed with jiff so DST change days are
//!   handled (decision recorded in ADR 0002; RESEARCH Open Question 2 / A9).
//! - "Ben açana kadar" ([`PauseChoice::Indefinite`]): no end.

use jiff::Zoned;
use sqlx::SqlitePool;

use crate::clock::Clock;
use crate::error::CoreError;
use crate::settings::{self, KEY_PAUSE};
use crate::state::{PauseChoice, PauseState};

/// Length of "1 saat" in milliseconds.
const ONE_HOUR_MS: i64 = 60 * 60 * 1000;

/// Resolves a user's pause choice at the zoned instant `now`.
pub fn resolve(choice: PauseChoice, now: &Zoned) -> Result<PauseState, CoreError> {
    let since_ms = now.timestamp().as_millisecond();
    let until_ms = match choice {
        PauseChoice::OneHour => Some(since_ms + ONE_HOUR_MS),
        PauseChoice::UntilTomorrow => {
            let midnight = now
                .tomorrow()
                .and_then(|t| t.start_of_day())
                .map_err(|e| CoreError::Invalid(format!("yarın gece yarısı hesaplanamadı: {e}")))?;
            Some(midnight.timestamp().as_millisecond())
        }
        PauseChoice::Indefinite => None,
    };
    Ok(PauseState {
        kind: choice,
        since_ms,
        until_ms,
    })
}

/// Whether `state` still pauses work at `now_ms`. The end is exclusive.
pub fn is_active(state: &PauseState, now_ms: i64) -> bool {
    match state.until_ms {
        None => true,
        Some(until) => now_ms < until,
    }
}

/// Resolves `choice` at the clock's current time and persists it, replacing
/// any existing pause.
pub async fn set(
    pool: &SqlitePool,
    choice: PauseChoice,
    clock: &dyn Clock,
) -> Result<PauseState, CoreError> {
    let now = clock.now_zoned();
    let state = resolve(choice, &now)?;
    settings::set(pool, KEY_PAUSE, &state, state.since_ms).await?;
    Ok(state)
}

/// Ends the pause ("Devam et"). Clearing when not paused is not an error.
pub async fn clear(pool: &SqlitePool) -> Result<(), CoreError> {
    settings::delete(pool, KEY_PAUSE).await
}

/// Returns the active pause at `now_ms`.
///
/// An expired pause is deleted and reported as `None`, so the caller sees the
/// pause end on the first tick after `until_ms`.
pub async fn current(pool: &SqlitePool, now_ms: i64) -> Result<Option<PauseState>, CoreError> {
    let stored: Option<PauseState> = settings::get(pool, KEY_PAUSE).await?;
    match stored {
        Some(state) if is_active(&state, now_ms) => Ok(Some(state)),
        Some(_) => {
            settings::delete(pool, KEY_PAUSE).await?;
            Ok(None)
        }
        None => Ok(None),
    }
}
