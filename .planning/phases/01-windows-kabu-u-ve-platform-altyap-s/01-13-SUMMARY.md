---
phase: 01-windows-kabu-u-ve-platform-altyap-s
plan: 13
subsystem: shell-runtime-tray-status
tags: [tauri, tray, scheduler, power-resume, win32, status, react-query, events, vitest, ci]
requires:
  - phase: 01-05
    provides: core Scheduler (ensure_jobs/spawn/tick), HEARTBEAT/DEMO_CHECK, health/recent_runs/last_check_at, pause model
  - phase: 01-07
    provides: notify::store::unread_count
  - phase: 01-08
    provides: tray_model::{TrayModel, MenuEntry, MenuId, TrayIconKind}, i18n Catalog
  - phase: 01-09
    provides: AppState, window::{toggle, show_and_focus}, ipc::builder
  - phase: 01-12
    provides: AppState.vault (vault.status()), AppState::new constructor
provides:
  - src-tauri/src/runtime.rs (build_scheduler, channels, start, shutdown_blocking)
  - src-tauri/src/win/power.rs (PowerRegisterSuspendResumeNotification → PowerEvent channel)
  - src-tauri/src/status.rs (build_snapshot, announce, publish, resume grace helpers)
  - src-tauri/src/tray.rs (init, refresh, handle_menu)
  - src-tauri/src/events.rs (StatusChanged event)
  - status_get / pause_set / pause_resume commands
  - AppState fields update, kick_tx, shutdown_tx, scheduler, awake_since_ms, power_reg (Windows), last_snapshot_ms, health_grace_until_ms; state::lock helper
  - UI: useStatusEvents, Durum page (health, son kontrol, son uyanma, catch-up), PauseControls, RunsList
affects: [01-14, 01-16, 01-17, phase-02-connectors]
tech-stack:
  added: []
  patterns:
    - "Scheduler senders live in AppState (RuntimeParts); receivers are handed to runtime::start (RuntimeInputs)"
    - "Every TickReport and a 60 s interval call status::publish → tray::refresh + StatusChanged emit"
    - "Snapshot-gap (>120 s) resume fallback + 90 s health grace window mask transient Error after wake"
    - "Tray rendered from the core TrayModel; menu re-sent only when entries changed, icon only when variant/theme changed"
    - "Sync tray/menu callbacks only spawn async work; shutdown closes the DB on a fresh std::thread with a 5 s bounded wait"
    - "UI display tick is a self-rescheduling setTimeout that only bumps a counter (no IPC)"
key-files:
  created:
    - src-tauri/src/runtime.rs
    - src-tauri/src/status.rs
    - src-tauri/src/events.rs
    - src-tauri/src/tray.rs
    - src-tauri/src/win/mod.rs
    - src-tauri/src/win/power.rs
    - src-tauri/src/commands/status.rs
    - ui/src/lib/events.ts
    - ui/src/routes/status/PauseControls.tsx
    - ui/src/routes/status/RunsList.tsx
    - ui/src/test/status.test.tsx
  modified:
    - src-tauri/src/lib.rs
    - src-tauri/src/state.rs
    - src-tauri/src/ipc.rs
    - src-tauri/src/commands/mod.rs
    - src-tauri/tests/bindings.rs
    - ui/src/bindings.ts
    - ui/src/App.tsx
    - ui/src/routes/StatusPage.tsx
    - ui/src/test/mockIpc.ts
key-decisions:
  - "runtime::start takes (app, scheduler, RuntimeInputs): the kick/shutdown senders must exist when AppState is built, so runtime::channels() splits senders (into AppState) from receivers (into start)"
  - "RuntimeHandles (managed) keeps the PowerEvent sender alive; on Windows the PowerRegistration owns its own clone"
  - "PowerRegistration owns Box::into_raw allocations for the sender context and DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS; Drop unregisters first and leaks both if unregistering fails (the OS could still call back)"
  - "shutdown_blocking is idempotent (static flag) so plan 01-16's on_before_exit can reuse it alongside RunEvent::Exit"
  - "tray::init failure is logged, not fatal: window and background runtime still work (core value: the shell must survive)"
  - "status::announce(app, &snap) is the shared 'refresh tray + emit' step; commands build one snapshot, announce it and return it"
  - "Restart-and-update menu action calls a placeholder install_update() that plan 01-16 replaces; it is unreachable until an update becomes Ready"
patterns-established:
  - "state::lock(&Mutex) recovers poisoned guards; never hold a guard across .await (read into a local first)"
requirements-completed: [SHELL-02, SHELL-06]
duration: ~30min
completed: 2026-12-15
---

# Phase 1 Plan 13: Background runtime, tray and live Durum page Summary

**The core scheduler now runs inside the Rust process with the heartbeat and demo jobs. It wakes on `PowerRegisterSuspendResumeNotification` resume events, or on a wall-clock/snapshot gap, and catches up once, in order. The tray renders the core `TrayModel` (Aç · son kontrol · Tümünü duraklat ▸ · Çık, with icon states for unread, paused and error). The Durum page shows live health, last check, last wake with the catch-up count, pause controls and recent runs marked "telafi", all pushed by `StatusChanged` events.**

## Performance

- **Duration:** ~30 min (plus CI wait)
- **Tasks:** 3 (4 commits: 2 feat, 1 test RED, 1 feat GREEN)
- **Files:** 11 created, 9 modified

## Accomplishments

- **Runtime (`runtime.rs`):**
  - `build_scheduler` registers `HEARTBEAT` (returns `Ok(())`) and `DEMO_CHECK` (`SELECT 1` on a cloned pool, logs `örnek kontrol çalıştı (telafi=…)`).
  - `start` runs `ensure_jobs()` → `spawn()` → an immediate `kick_tx.send(())`, so the heartbeat runs at startup.
  - It registers power events on Windows and spawns two tasks: a report consumer (a resume moves `awake_since_ms`, opens a 90 s health grace window and logs the cause and catch-up count; an expired pause is logged) and a 60 s publisher. Both stop on shutdown.
- **`shutdown_blocking`:**
  - sends shutdown and drops the power registration;
  - closes the DB on a fresh `std::thread` that runs `block_on(db::close)`, waiting with `recv_timeout(5 s)`;
  - is wired to `RunEvent::Exit`.
- **Power (`win/power.rs`):** the callback only does `tx.send(..)` and returns 0. The registration unregisters in `Drop` before it frees the context and parameters.
- **Status (`status.rs`):**
  - `build_snapshot` fills every `StatusSnapshot` field from its real source.
  - A gap of more than 120 s since the last snapshot counts as a wake: it moves `awake_since_ms` forward, opens the grace window and kicks the scheduler.
  - `mask_error_in_grace` reports Error as Ok only inside the grace window.
  - Four `health_grace_*` tests cover this.
- **Commands:** `status_get`, `pause_set(choice)` (set, then kick, then announce, then return) and `pause_resume` (clear, then kick, then announce, then return). The `StatusChanged` event is registered, and the bindings are regenerated and checked by the bindings test.
- **Tray (`tray.rs`):**
  - `TrayIconBuilder::with_id("main")` with `show_menu_on_left_click(false)`. A left-click mouse-up toggles the window. Hovering (`Enter`) refreshes the tooltip.
  - Menu events go through `MenuId::parse`; unknown ids are ignored.
  - The pause items call `pause::set`/`clear`, kick the scheduler and publish. Çık sends shutdown and calls `app.exit(0)`.
  - `refresh` re-sends the menu only when its entries changed, always updates the tooltip, and changes the icon only when the variant or the `SystemUsesLightTheme` value changed.
  - tray.rs contains no Turkish literals.
- **UI:**
  - `useStatusEvents` is mounted once in App and writes each `StatusChanged` payload into `queryKeys.status`.
  - StatusPage shows a health dot (emerald/amber/red), Son kontrol (or "Henüz kontrol yapılmadı"), Son uyanma, the "Kaçırılan kontroller" line and the version row. A display-only `useDisplayTick(30_000)` (self-rescheduling `setTimeout`) keeps relative times current.
  - PauseControls is a popover menu (Escape or an outside click closes it) or, while paused, the pause label with today/tomorrow/date wording plus a Devam et button. Its mutations write the returned snapshot into the cache.
  - RunsList shows a "telafi" pill on catch-up runs.

## Task Commits

1. **Task 1: scheduler runtime, power callback, status snapshot and commands:** `10253ae` (feat)
2. **Task 2: tray icon, dynamic menu, tooltip and icon state:** `a527da0` (feat)
3. **Task 3 RED: Durum page tests:** `3d5872c` (test)
4. **Task 3 GREEN: live Durum page, pause controls and runs list:** `34d5fe5` (feat)

## Verification

| Check | Result |
|---|---|
| `cargo fmt --all --check` | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo test --workspace` | all pass |
| `cargo test -p mornfold-app health_grace_` | 4 passed |
| `cargo test -p mornfold-core tray_model` | 7 passed |
| `cargo xwin check --target x86_64-pc-windows-msvc -p mornfold-app --tests` | success, no warnings |
| Bindings drift (`--test bindings` + `git diff --exit-code ui/src/bindings.ts`) | clean; the bindings test now also requires statusGet/pauseSet/pauseResume/statusChanged/recentRuns |
| `pnpm -C ui build`, `tsc --noEmit`, `biome ci .` | pass |
| `pnpm -C ui exec vitest run` | 51 passed (status.test.tsx: 8; 3 repeated runs, stable) |
| `grep -rln block_on src-tauri/src` | only `lib.rs` (inside `fn setup`) and `runtime.rs` (inside the `std::thread::spawn` closure) |
| `grep -rn tokio::time::sleep_until src-tauri/src`, `grep -rn setInterval ui/src` | no output |
| Tray literal grep (`"Aç"`, `"Çık"`, `"Devam et"`, `"Tümünü duraklat"` in tray.rs) | no output |
| Secret-pattern scan over crates, src-tauri, ui/src | no output |
| `bash scripts/ci-wait.sh` | exit 0: linux `success`, windows `success` on `34d5fe5` (first iteration, no fixes needed) |

The Windows release smoke run (`Mornfold.exe --minimized`, 20 s) logged `güç bildirimleri kaydedildi`, `Mornfold 0.1.0 başlatıldı (minimized=true)` and `zamanlayıcı başlatıldı` with no WARN or ERROR lines. The tray, the scheduler and the power registration were all active and the process did not exit.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 3 - Blocking] `runtime::start` signature includes the receivers**
- **Found during:** Task 1
- **Issue:** The contract puts `kick_tx` and `shutdown_tx` in `AppState`, and `start(app, scheduler)` must run after the state is managed. The matching receivers therefore have to be created before the state and passed in somehow.
- **Fix:** `runtime::channels(scheduler)` returns `(RuntimeParts, RuntimeInputs)`. `AppState::new` takes the parts, and `start(app, scheduler, inputs)` takes the receivers plus the power sender. `start` returns `RuntimeHandles`, which is managed so the power sender stays alive.
- **Files modified:** src-tauri/src/runtime.rs, src-tauri/src/state.rs, src-tauri/src/lib.rs
- **Commit:** 10253ae

**2. [Rule 1 - Bug] A MutexGuard was held across `.await` in `build_snapshot`**
- **Found during:** Task 1, first build. The future was not `Send`, so the commands would not compile.
- **Fix:** `update` is read into a local before the first await.
- **Commit:** 10253ae

**3. [Rule 2 - Robustness] Non-fatal tray init and an idempotent `shutdown_blocking`**
- `tray::init` errors are logged instead of failing `setup`, so a tray failure never stops the app from starting.
- A static flag makes `shutdown_blocking` safe to call twice (Exit, plus plan 01-16's `on_before_exit`).
- **Commits:** a527da0, 10253ae

**4. [Rule 2] `mockIpc.ts` gained a default `status_get` snapshot**
- App, and therefore StatusPage, now queries `status_get` in the existing layout tests. The default returns a neutral snapshot.
- **Commit:** 34d5fe5

### Other notes

- `src-tauri/tests/bindings.rs` also checks the five new binding names, so the contract test covers the new IPC surface.
- Comments that used the word `block_on` outside the permitted sites were reworded so the plan's grep rule holds literally.
- Two extra UI tests: the returned pause snapshot replaces the page state ("Duraklatıldı · devam: yarın 00:00"), and Degraded/Failed/TimedOut labels render.

## TDD Gate Compliance

- Task 3: RED `3d5872c` failed because `../lib/events` did not exist yet. GREEN `34d5fe5` passes all 8 tests. No refactor commit was needed.
- Tasks 1 and 2 are `type="auto"` without TDD. The `health_grace_*` unit tests were committed together with their implementation in `10253ae`.

## Known Stubs

- `src-tauri/src/tray.rs` `install_update()` only logs. Plan 01-16 replaces it with the updater's async install path. It cannot be reached until plan 01-16 sets `UpdateState::Ready`: the menu item is rendered only when an update is ready, and the handler re-checks that state.
- `AppState.update` stays `UpdateState::Idle` until plan 01-16 drives it. This is by design per the plan.

## Threat Flags

None. The only new surface is the threat model's own: the OS power callback (T-01-13-01), tray menu ids (T-01-13-03) and the pause commands. Every `mitigate` disposition is implemented.

## Notes for downstream plans

- **01-16 (updater):**
  - Register `UPDATE_CHECK` in `runtime::build_scheduler`.
  - Write `AppState.update` through `state::lock`, then call `status::publish(app)` so the tray shows "Yeniden başlat ve güncelle".
  - Replace `tray::install_update`.
  - `runtime::shutdown_blocking` is safe to call from `on_before_exit`.
- **01-14 (toasts):** after creating a notification, call `status::publish(app)` so the unread dot and the tooltip count update.
- **Manual UAT (owner's Win11 PC):**
  - Left-click toggle, the right-click menu and the pause durations.
  - Sleep for more than 2 minutes, then wake: catch-up runs once, Durum shows "telafi", and there is no red flash.
  - Icon variants in the light and dark taskbar themes, and the tooltip text.

## Self-Check: PASSED

All 11 created files exist; commits 10253ae, a527da0, 3d5872c and 34d5fe5 are on `ccr-e73457d9-wk20wi`, and CI is green on 34d5fe5.
