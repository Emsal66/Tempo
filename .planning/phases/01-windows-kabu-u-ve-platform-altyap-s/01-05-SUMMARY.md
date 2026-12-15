---
phase: 01-windows-kabu-u-ve-platform-altyap-s
plan: 05
subsystem: core-scheduler
tags: [scheduler, catch-up, sleep-resume, pause, jiff, sqlite, tokio]
requires:
  - 01-01 (clock, db, settings, state contract types, jobs/job_runs schema)
provides:
  - scheduler::{Scheduler, JobDef, HEARTBEAT, DEMO_CHECK, UPDATE_CHECK, JobContext, JobFuture, JobHandler, TickCause, ResumeCause, TickReport, SchedulerSignals, TICK_INTERVAL, GAP_THRESHOLD_MS}
  - scheduler::{recent_runs, last_check_at, health}
  - pause::{resolve, is_active, set, clear, current}
affects: [01-13, 01-16]
tech-stack:
  added: []
  patterns:
    - "Wall-clock next_run_at in SQLite + 30 s polling tick; reschedule from tick time (now + interval), never old slot + interval"
    - "Resume = power event OR wall-clock gap > 90 s between ticks"
    - "Per-run tokio::spawn + tokio::time::timeout; handler invoked inside the task so even synchronous panics are isolated"
    - "Pause expiry checked on read (pause::current) each tick; no timers"
key-files:
  created:
    - crates/mornfold-core/src/scheduler/store.rs
    - crates/mornfold-core/src/scheduler/runner.rs
    - crates/mornfold-core/tests/scheduler.rs
    - crates/mornfold-core/tests/pause.rs
  modified:
    - crates/mornfold-core/src/scheduler/mod.rs
    - crates/mornfold-core/src/pause.rs
decisions:
  - "catch_up = resume detected in the tick OR overdue > GAP_THRESHOLD_MS (90 s); the old '> interval' rule is not used"
  - "last_catch_up_count is only updated by ticks that detected a resume or ran catch-up runs, so the status screen keeps showing the last catch-up instead of resetting to 0 thirty seconds later"
  - "last_tick_ms is refreshed after the due-job loop as well, so a long job (update_check, up to 600 s) is not misread as a clock gap on the next tick"
  - "ensure_jobs also closes out job_runs left 'Running' by a previous process as Failed('interrupted'); the spawn loop aborts an in-progress tick on shutdown instead of waiting up to the 600 s update_check timeout"
  - "A corrupt stored pause JSON is cleared (with a warning) instead of failing every tick, so it can never stop the heartbeat"
  - "Dropping the shutdown watch sender stops the loop (treated like shutdown = true); closed power/kick channels are disabled, not spun on"
  - "Run ids use a monotonic ulid::Generator so ids sort in creation order within one millisecond"
metrics:
  duration: "~25 min"
  completed: 2026-12-15
  tasks: 2
  files: 6
---

# Phase 1 Plan 05: Persistent scheduler and pause model Summary

`mornfold-core` now has a SQLite-backed scheduler with wall-clock `next_run_at`. After any sleep, every overdue job runs exactly once, oldest slot first, and is rescheduled from the tick time. A run is marked "telafi" (catch-up) when a power event or a clock gap over 90 s was seen in that tick, or when the job is more than 90 s overdue. Each run executes in its own task with a timeout, so a panic is recorded as `Failed("panic")` and a hang as `TimedOut`. The pause-all model (D-13) supports 1 saat, Yarına kadar (next local midnight, DST-safe via jiff `start_of_day`) and Ben açana kadar. An expired pause is cleared on the first tick after it ends.

## What was built

- **Task 1: `pause.rs`**
  - `resolve` / `is_active` (end is exclusive) / `set` / `clear` / `current`.
  - The pause is stored as `PauseState` JSON under `settings::KEY_PAUSE`.
  - `current()` deletes an expired row and returns `None`.
- **Task 2: `scheduler/`**
  - `mod.rs`: the full contract. The constants `HEARTBEAT` (300 s, not pausable, runs at startup), `DEMO_CHECK` (900 s, pausable) and `UPDATE_CHECK` (21600 s, 600 s timeout, not pausable, runs at startup), plus `TICK_INTERVAL` = 30 s and `GAP_THRESHOLD_MS` = 90 000.
  - `store.rs`: all SQL, as static strings with binds only:
    - due-job query `... ORDER BY next_run_at, id`
    - upsert that keeps an existing slot
    - `UPDATE jobs SET next_run_at = MIN(next_run_at, ?1)` for startup jobs
    - run insert/finish and `UPDATE jobs SET last_run_at ..., next_run_at` after each run
    - `recent_runs`, `last_check_at` and `health` (Error when the heartbeat is older than 3×300 s, measured from the later of its last run and `awake_since`; Degraded when any enabled job has 3 or more consecutive failures)
  - `runner.rs`: `Scheduler::{new, register, ensure_jobs, tick, spawn, last_resume_ms, last_catch_up_count}`.
    - Gap detection runs before any job.
    - `pause::current` is checked every tick; pausable jobs are skipped while paused.
    - Jobs with no registered handler are logged with `tracing::warn!` and skipped.
    - Error text is cut to 500 characters.
    - `spawn` waits on `select!` over the timer, power events (only `Resumed` ticks), kicks and shutdown. Each tick runs in its own task, so a panic inside a tick is logged and the loop keeps going.

## Verification

| Check | Result |
|---|---|
| `cargo test -p mornfold-core --test pause` | 11 passed (all `pause_*`) |
| `cargo test -p mornfold-core --test scheduler` | 21 passed (13 behaviour bullets + 8 extra) |
| `cargo test -p mornfold-core catch_up` | 6 passed, including `catch_up_after_short_sleep_resume` and `catch_up_overdue_without_resume` |
| `cargo test -p mornfold-core` (all) | 40 passed (8 foundation + 11 pause + 21 scheduler) |
| 5 repeated runs of pause + scheduler | stable, no flakes |
| `cargo clippy -p mornfold-core --all-targets -- -D warnings` | clean |
| `cargo fmt --check -p mornfold-core` | clean |
| store.rs contains `ORDER BY next_run_at, id` and `UPDATE jobs SET` | yes |
| unsafe-SQL grep (`query!`, `query_as!`, `format!("SELECT/UPDATE`, `AssertSqlSafe`) in `src/scheduler` | no output |
| runner.rs has `is_panic` and `GAP_THRESHOLD_MS`; the catch-up rule uses `resume`; no `> interval_ms` | yes |
| pause.rs has `start_of_day` and `KEY_PAUSE`, and no `tokio::time::sleep` | yes |

## Commits

| Task | Commit | Message |
|---|---|---|
| 1 (RED) | 09e2d3e | test(01-05): add failing pause model tests |
| 1 (GREEN) | 8dc0cd6 | feat(01-05): implement pause model with DST-safe until-tomorrow |
| 2 (RED) | 3a768b1 | test(01-05): add failing scheduler tests |
| 2 (GREEN) | 1768f63 | feat(01-05): implement persistent scheduler with coalesced catch-up |

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 3 - Blocking] `timed_out_job` cannot use `start_paused`**
- **Found during:** Task 2, GREEN run.
- **Issue:** With `#[tokio::test(start_paused = true)]`, tokio auto-advances the paused clock while sqlx waits on its SQLite worker thread (a plain OS thread, not `spawn_blocking`). The pool's acquire timeout fires and `db::open_memory()` fails with `PoolTimedOut` before any job runs.
- **Fix:** The test runs in real time with a 1 s job timeout and a handler that sleeps for an hour. It asserts `TimedOut`, the stored status and `consecutive_failures`, and adds about 1 s to the suite. A comment in the test explains why.
- **Files modified:** crates/mornfold-core/tests/scheduler.rs
- **Commit:** 1768f63

**2. [Rule 2 - Correctness] Robustness additions in the runner**
- Runs left `Running` by a crash or a forced quit are closed out as `Failed("interrupted")` in `ensure_jobs`.
- An in-progress tick is aborted on shutdown.
- A corrupt pause JSON is cleared instead of failing every tick, which would have stopped the heartbeat.
- `last_tick_ms` is refreshed after long jobs, so they do not trigger false clock-gap resumes.
- Each tick runs in its own task, so a panic inside the tick itself cannot end the loop.
- All of these are covered by tests (`ensure_jobs_fails_interrupted_runs`, `spawn_loop_survives_dropped_inputs`) or are defensive paths.
- **Commit:** 1768f63

### Additions within plan scope

- Extra tests:
  - `catch_up_ties_ordered_by_id`
  - `failed_job_error_is_truncated_and_success_resets_failures`
  - `job_without_handler_is_skipped`
  - `paused_update_check_still_runs`
  - `ensure_jobs_fails_interrupted_runs`
  - `last_check_at_and_recent_runs`
  - `health_error_without_any_heartbeat`
  - `spawn_loop_survives_dropped_inputs`
- Extra pause tests: the exclusive end boundary, the fall-back DST day, `set` using the clock's time zone, and "never paused".

## TDD Gate Compliance

- Task 1: RED `09e2d3e` (compile failure: `pause::*` missing), then GREEN `8dc0cd6`.
- Task 2: RED `3a768b1` (compile failure: `scheduler::runner` missing), then GREEN `1768f63`.
- RED is a build failure, not an assertion failure, because the contract functions did not exist yet. No REFACTOR commit was needed.

## Notes for downstream plans

- **01-13 (runtime):**
  - Call `ensure_jobs()` once at startup, then `Arc::new(sched).spawn(signals)`, then send one kick right away. The loop does not tick on its own before the first signal or 30 s.
  - Forward `PowerEvent::Resumed` from the Win32 callback with a non-blocking `send` on the unbounded channel.
  - The loop stops on `shutdown_tx.send(true)` or when the sender is dropped.
  - For the status screen, use `last_resume_ms()`, `last_catch_up_count()`, `recent_runs`, `last_check_at` and `health(pool, now, awake_since)`. Pass the last resume time, or the app start time if there was no resume, as `awake_since`.
- **01-16 (updater):** register `UPDATE_CHECK` with a handler that captures what it needs. The scheduler passes only a `JobContext`.
- Handler closures must return `JobFuture` (`Box::pin(async move { ... })`). Annotate the closure's return type (`|ctx: JobContext| -> JobFuture`) so the compiler infers it.
- `cargo xwin check` was not re-run for this plan. The changes are platform-independent Rust and add no new dependencies.

## Known Stubs

None. Both stub modules from plan 01-01 owned by this plan (`scheduler/mod.rs`, `pause.rs`) are now fully implemented.

## Threat Flags

None. No network, IPC or auth surface was added. Mitigations T-01-05-01..04 are implemented and tested.

## Self-Check: PASSED

All 6 key files exist, and commits 09e2d3e, 8dc0cd6, 3a768b1 and 1768f63 are on the worktree branch.
