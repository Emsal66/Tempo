---
phase: 01-windows-kabu-u-ve-platform-altyap-s
plan: 08
subsystem: core-i18n-tray
tags: [i18n, tray, relative-time, insta, snapshots, tdd]
requires:
  - 01-01 (state::{PauseState, PauseChoice, Health}, clock::FakeClock, CoreError)
  - 01-02 (ui/src/i18n/tr.json keys tray.*, pause.*, time.lastCheck.*, toast.*, job.*)
provides:
  - i18n::{Catalog (turkish, from_json, t, t_args, has), SHELL_KEYS}
  - relative_time::{last_check_label, pause_label}
  - tray_model::{TrayModel (menu, tooltip, icon), MenuId (as_str, parse), MenuEntry, TrayIconKind, MAX_TOOLTIP_CHARS}
affects: [01-13, 01-14, 01-16]
tech-stack:
  added: []
  patterns:
    - "Single string source: Rust embeds ui/src/i18n/tr.json via include_str! and flattens to dotted keys"
    - "Pure tray model rendered by a thin shell; behaviour pinned by insta JSON snapshots"
    - "No user-facing literals in Rust modules; acceptance greps enforce it"
key-files:
  created:
    - crates/mornfold-core/tests/i18n.rs
    - crates/mornfold-core/tests/relative_time.rs
    - crates/mornfold-core/tests/tray_model.rs
    - crates/mornfold-core/tests/snapshots/tray_model__menu_normal.snap
    - crates/mornfold-core/tests/snapshots/tray_model__menu_paused_until_tomorrow.snap
    - crates/mornfold-core/tests/snapshots/tray_model__menu_update_ready.snap
  modified:
    - crates/mornfold-core/src/i18n.rs
    - crates/mornfold-core/src/relative_time.rs
    - crates/mornfold-core/src/tray_model.rs
decisions:
  - "TrayModel implements Default by hand (health = Health::Ok) instead of deriving it: Health in state.rs (owned by 01-01) has no Default, and editing state.rs during the parallel wave risks merge conflicts"
  - "Catalog::from_json rejects non-string leaves and non-object roots (CoreError::Invalid), so a malformed tr.json fails tests instead of silently dropping keys"
  - "Health::Degraded maps to the Normal icon; only Error dims the icon (D-12 priority Error > Paused > Unread > Normal)"
  - "SHELL_KEYS also lists job.heartbeat, job.demo_check and job.update_check so job names shown from Rust are covered"
metrics:
  duration: "~15 min"
  completed: 2026-12-15
  tasks: 2
  files: 9
---

# Phase 1 Plan 08: Rust i18n Catalog, Relative Time and Tray Model Summary

Rust now reads the same `ui/src/i18n/tr.json` as the UI through a flattened `Catalog`. The plan also adds the "son kontrol: X dk önce" and pause-label formatters and a pure, snapshot-tested `TrayModel`. That model produces the right-click menu, the 127-character tooltip and the icon state (Error > Paused > Unread > Normal), so plan 01-13's Windows shell only has to render it.

## What Was Built

### Task 1: Catalog over the shared tr.json, and relative-time labels
- `i18n.rs`: `include_str!("../../../ui/src/i18n/tr.json")` is parsed once with `OnceLock`, and nested objects are flattened to `a.b.c` keys.
  - `t()` returns the key itself plus a `tracing::warn!` when a key is missing.
  - `t_args()` replaces every `{{name}}`.
  - `has()` is true only for string leaves.
  - `SHELL_KEYS` lists every key Rust uses in Phase 1.
- `relative_time.rs`:
  - `last_check_label` uses integer division: under 60 s is "az önce", then dk, sa and gün. `None` gives "henüz yok", and a future timestamp (clock skew) gives "az önce".
  - `pause_label` converts `until_ms` into `now`'s time zone and compares local calendar dates to pick `bugün HH:MM`, `yarın HH:MM` or `dd.MM.yyyy HH:MM`. Indefinite pauses get "siz açana kadar".
- Tests: 5 i18n tests (key coverage, interpolation, missing key, Turkish characters, invalid JSON) and 3 relative_time tests (all boundaries, pause labels, and the case where the UTC date differs from the local date).

### Task 2: Tray model (D-11, D-12, D-13, D-02)
- `MenuId` has stable string ids (`open`, `status`, `pause_status`, `pause_1h`, `pause_tomorrow`, `pause_indefinite`, `resume`, `restart_update`, `quit`). It serializes as its `as_str()` value, and `parse` is strict: unknown ids return `None` (T-01-08-03).
- `menu()` builds, in order:
  1. Aç
  2. A disabled last-check line
  3. The "Tümünü duraklat" submenu (1 saat, Yarına kadar, Ben açana kadar). When paused, it is replaced by a disabled pause-status line plus "Devam et".
  4. "Yeniden başlat ve güncelle", only when an update is ready
  5. A separator
  6. Çık
- `tooltip()` joins its parts with " · " in this order: app name, last check, unread count (if > 0), pause label (if paused), error (if Health::Error). It is cut to 127 characters with a trailing "…".
- `icon()` returns Error > Paused > Unread > Normal.
- Tests: 7 tray_model tests (3 insta snapshots, icon priority, tooltip contents, tooltip truncation with a long custom pause label, MenuId round-trip).

## Verification

- `cargo test -p mornfold-core`: all suites pass (foundation 8, i18n 5, relative_time 3, tray_model 7).
- `cargo clippy -p mornfold-core --all-targets -- -D warnings`: clean.
- `cargo fmt -p mornfold-core --check`: clean.
- The acceptance greps for Turkish literals in `relative_time.rs` and `tray_model.rs` print nothing.
- Each snapshot contains the strings its acceptance criterion requires:
  - `menu_normal`: Tümünü duraklat, Ben açana kadar, Çık
  - `menu_paused_until_tomorrow`: Devam et, yarın 00:00
  - `menu_update_ready`: Yeniden başlat ve güncelle

## TDD Gate Compliance

Each task has a RED `test(01-08)` commit followed by a GREEN `feat(01-08)` commit:
- Task 1: 1489b41 then 8a2a0dc
- Task 2: 4a23eee then 9bcb579

No refactor commit was needed. In both RED runs the tests failed to compile because the APIs did not exist yet.

## Deviations from Plan

**1. [Rule 3 - Blocking] Hand-written `Default` for `TrayModel`**
- **Found during:** Task 2
- **Issue:** The contract specifies `#[derive(Default)]` with `health` defaulting to Ok, but `state::Health` has no `Default` impl.
- **Fix:** I implemented `Default for TrayModel` by hand with `health: Health::Ok`. The public behaviour is the same (`TrayModel::default().health == Health::Ok` is tested), and `state.rs`, which plan 01-01 owns, is untouched.
- **Files modified:** crates/mornfold-core/src/tray_model.rs
- **Commit:** 9bcb579

**2. [Rule 1 - Bug] Reworded doc comments to satisfy the no-Turkish-literal grep**
- **Found during:** Task 1
- **Issue:** The acceptance grep matched quoted Turkish examples in the `relative_time.rs` doc comments.
- **Fix:** The doc comments now refer to catalog keys (`time.lastCheck.*`, `pause.when.*`) instead.
- **Commit:** 8a2a0dc

## Known Stubs

None.

## Threat Flags

None. The plan adds no network, file-access or IPC surface. T-01-08-01 is mitigated: `i18n_shell_keys_exist` and `i18n_from_json_rejects_invalid` fail CI on a broken catalog. T-01-08-03 is mitigated by `MenuId::parse` returning `None` for unknown ids.

## Self-Check: PASSED
- FOUND: crates/mornfold-core/src/i18n.rs, relative_time.rs, tray_model.rs
- FOUND: tests/i18n.rs, tests/relative_time.rs, tests/tray_model.rs and the 3 snapshot files
- FOUND commits: 1489b41, 8a2a0dc, 4a23eee, 9bcb579
