//! Turkish relative time labels (`time.lastCheck.*`) — plan 01-08.
//!
//! Every word comes from the shared catalog ([`crate::i18n::Catalog`]); this
//! module only does the arithmetic and calendar math.

use jiff::Zoned;

use crate::i18n::Catalog;
use crate::state::{PauseChoice, PauseState};

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;

/// Last-check line for the tray tooltip and menu (SHELL-06), built from the
/// `time.lastCheck.*` templates.
///
/// Integer division, so 59 s is `justNow` and 119 s is one minute. A last
/// check in the future (clock skew) also reads as `justNow`.
pub fn last_check_label(last_ms: Option<i64>, now_ms: i64, cat: &Catalog) -> String {
    let Some(last_ms) = last_ms else {
        return cat.t("time.lastCheck.never");
    };
    let diff = now_ms.saturating_sub(last_ms);
    if diff < MINUTE_MS {
        cat.t("time.lastCheck.justNow")
    } else if diff < HOUR_MS {
        count_label(cat, "time.lastCheck.minutes", diff / MINUTE_MS)
    } else if diff < DAY_MS {
        count_label(cat, "time.lastCheck.hours", diff / HOUR_MS)
    } else {
        count_label(cat, "time.lastCheck.days", diff / DAY_MS)
    }
}

/// Pause status line (D-13) from `pause.status.until` (with a `pause.when.*`
/// resume time) or `pause.status.indefinite`. Dates are compared on the local
/// calendar of `now`'s time zone.
pub fn pause_label(state: &PauseState, now: &Zoned, cat: &Catalog) -> String {
    let until = match (state.kind, state.until_ms) {
        (PauseChoice::Indefinite, _) | (_, None) => None,
        (_, Some(ms)) => jiff::Timestamp::from_millisecond(ms).ok(),
    };
    let Some(until) = until else {
        return cat.t("pause.status.indefinite");
    };
    let when = when_label(&until.to_zoned(now.time_zone().clone()), now, cat);
    cat.t_args("pause.status.until", &[("when", &when)])
}

/// Resume time: `pause.when.today`, `pause.when.tomorrow` or
/// `pause.when.date` (dd.MM.yyyy), each with HH:MM.
fn when_label(at: &Zoned, now: &Zoned, cat: &Catalog) -> String {
    let time = at.strftime("%H:%M").to_string();
    let today = now.date();
    let date = at.date();
    if date == today {
        cat.t_args("pause.when.today", &[("time", &time)])
    } else if today.tomorrow().is_ok_and(|t| t == date) {
        cat.t_args("pause.when.tomorrow", &[("time", &time)])
    } else {
        let day = at.strftime("%d.%m.%Y").to_string();
        cat.t_args("pause.when.date", &[("date", &day), ("time", &time)])
    }
}

fn count_label(cat: &Catalog, key: &str, count: i64) -> String {
    cat.t_args(key, &[("count", &count.to_string())])
}
