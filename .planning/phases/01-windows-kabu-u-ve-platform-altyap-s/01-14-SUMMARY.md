---
phase: 01-windows-kabu-u-ve-platform-altyap-s
plan: 14
subsystem: shell-toasts-deeplinks
tags: [tauri, winrt, toast, aumid, playsound, deep-link, single-instance, protocol-activation, specta, ci]
requires:
  - phase: 01-07
    provides: notify::{toast_xml, ToastSpec, deeplink::parse, store::{create, authorize, mark_all_read, source_of}, sound::{decide, apply_mute, load, save, file_uri}, Notifier}
  - phase: 01-08
    provides: Catalog::turkish() toast.* strings
  - phase: 01-09
    provides: window::show_and_focus, StartupArgs.deep_link, single-instance deep-link forwarding
  - phase: 01-13
    provides: status::publish, AppState.update, state::lock
provides:
  - src-tauri/src/win/toast.rs (aumid, show, toasts_enabled)
  - src-tauri/src/win/sound.rs (windows_accepts_notifications, play)
  - src-tauri/src/notifier.rs (NotificationRequest, ButtonKind, ShellNotifier, send, mark_all_read_and_publish)
  - src-tauri/src/deeplink.rs (handle_url, spawn_handle, navigate, section_for)
  - events::Navigate { route, section } and AppState.pending_nav
  - commands notify_test, sound_settings_get, sound_settings_set, sound_unmute, notifications_mark_all_read
  - ui_ready now returns Option<Navigate>
  - src-tauri/tests/toast_loadxml.rs (Windows-only)
affects: [01-15, 01-16, phase-02-connectors]
tech-stack:
  added: []
  patterns:
    - "Toast pipeline: notifications row (id = single-use token) → ToastSpec → core toast_xml → WinRT LoadXml/Show under the AUMID → optional strategy-B PlaySoundW → status::publish"
    - "Every mornfold:// URL goes parse → authorize before any effect; refused links are only logged"
    - "pending_nav and the ui_ready flag change under one mutex, so a cold-start navigation is either returned by ui_ready or emitted as an event, never lost"
    - "show_and_focus spawns mark_all_read_and_publish (sync callers never await)"
key-files:
  created:
    - src-tauri/src/win/toast.rs
    - src-tauri/src/win/sound.rs
    - src-tauri/src/notifier.rs
    - src-tauri/src/deeplink.rs
    - src-tauri/src/commands/notify.rs
    - src-tauri/tests/toast_loadxml.rs
  modified:
    - src-tauri/src/lib.rs
    - src-tauri/src/state.rs
    - src-tauri/src/events.rs
    - src-tauri/src/ipc.rs
    - src-tauri/src/window.rs
    - src-tauri/src/win/mod.rs
    - src-tauri/src/commands/mod.rs
    - src-tauri/src/commands/system.rs
    - src-tauri/tests/bindings.rs
    - ui/src/bindings.ts
key-decisions:
  - "The AUMID choice is a pure notifier::aumid_for(exe_dir, identifier, dev_aumid) so it is unit-tested on Linux; win::toast::aumid only supplies current_exe's directory"
  - "If the bundled WAV cannot be resolved, the toast falls back to the Windows default sound (or stays silent when sound is off) instead of pointing <audio src> at nothing"
  - "Cold start reads the deep-link plugin's get_current first and falls back to StartupArgs.deep_link; on_open_url covers warm and second-instance activations"
  - "Debug Windows builds call deep_link().register_all() so dev smoke runs can receive toast clicks; installed builds rely on the NSIS registration"
patterns-established:
  - "Notifications from shell code go through notifier::send(app, NotificationRequest), never directly to WinRT"
requirements-completed: [SHELL-05]
duration: ~35min
completed: 2026-12-15
---

# Phase 1 Plan 14: Clickable, branded toasts and mornfold:// activation Summary

**The shell now shows toasts built by core: each one is recorded first (its id is the single-use action token), rendered by `toast_xml`, loaded with WinRT `XmlDocument.LoadXml` and shown through `CreateToastNotifierWithId` under the bundle identifier (PowerShell's AUMID only for executables under `target\`). The Mornfold ping plays through `<audio src>` (strategy A) or `PlaySoundW` after the OS checks (strategy B). Every `mornfold://` activation, warm, cold or forwarded by a second instance, goes through the core allowlist and token check before it navigates, mutes or opens the update section. Showing the window marks notifications read, so the tray dot clears.**

## Performance

- **Duration:** ~35 min (plus CI wait)
- **Tasks:** 2 (2 feat commits)
- **Files:** 6 created, 10 modified

## Accomplishments

- **`win/toast.rs`** (`#![cfg(windows)]`): `aumid(app)`, `show(aumid, xml)` (`XmlDocument::new` → `LoadXml` → `CreateToastNotification` → `CreateToastNotifierWithId(..).Show`) and `toasts_enabled(aumid)` (`ToastNotifier::Setting() == Enabled`). Neither notification crate is used; `src-tauri/Cargo.toml` contains neither name.
- **`win/sound.rs`** (`#![cfg(windows)]`): `windows_accepts_notifications()` (`SHQueryUserNotificationState == QUNS_ACCEPTS_NOTIFICATIONS`) and `play(path)` (`PlaySoundW` with `SND_FILENAME | SND_ASYNC | SND_NODEFAULT`).
- **`notifier.rs`:**
  - `send(app, req)` runs the whole pipeline: `store::create`, then `sound::load` and the WAV resource → `file_uri` → `decide`, then `build_spec` → `toast_xml` → show, then strategy-B playback, then `status::publish`.
  - Strategy B plays only when `app_should_play`, Windows allows our toasts, and the user accepts notifications.
  - Every link carries the notification id. "Aç" opens the route, "Sessize al" is `act/mute?for=1h`, and "Yeniden başlat" is `act/update`.
  - `ShellNotifier` implements the core `Notifier` trait. On Linux it logs `bildirim (geliştirme): …` instead of showing anything.
  - `mark_all_read_and_publish` returns 0 when there is no state yet and publishes only when rows changed.
- **`window::show_and_focus`** spawns `mark_all_read_and_publish`, so a tray click, a second launch or `ui_ready` clears the unread dot.
- **Commands:**
  - `notify_test` sends source `system`, route Settings, with the [Open, Mute] buttons.
  - `sound_settings_get` and `sound_settings_set`. The setter rejects `per_source` keys outside `KNOWN_SOURCES` with `AppError::Invalid`.
  - `sound_unmute` and `notifications_mark_all_read`.
- **`deeplink.rs`:**
  - `handle_url` parses the URL first. A parse error is logged with the URL cut to 80 characters, and the window does not change.
  - It then authorizes. A token error is logged at info level and ignored.
  - `Navigate` derives the section from `store::source_of`: Settings with `updates` gives `updates`, any other Settings link gives `notifications`, and Home/Status get no section.
  - `Mute` runs in a fixed order: `apply_mute`, then `save` (awaited), then navigate, then `status::publish`.
  - `Update` logs `güncelleme hazır değil` unless the state is `Ready`, then opens Settings → `updates`. Plan 01-16 adds the install branch.
  - `navigate` either shows the window and emits `Navigate`, or stores the request in `pending_nav` and sets `show_on_ready`.
- **`lib.rs`:**
  - `init_deep_links` registers `on_open_url` for the warm and second-instance paths.
  - It handles `get_current()` for a cold start, falling back to `StartupArgs.deep_link`.
  - Debug Windows builds call `register_all()`.
- **`ui_ready`** takes `pending_nav` under the same lock that flips the flag and returns it. `App.tsx` still ignores the value until plan 01-15 uses it.
- **`tests/toast_loadxml.rs`** (`#![cfg(windows)]`) loads three specs into WinRT: custom audio with a Turkish percent-encoded path, silent, and an adversarial title. For the adversarial title it asserts exactly 2 `<action>` elements.

## Task Commits

1. **Task 1: WinRT toast display, sound strategies, ShellNotifier, notify commands and mark-read on show:** `93bca31` (feat)
2. **Task 2: mornfold:// activation routing with token authorization:** `7439d54` (feat)

## Verification

| Check | Result |
|---|---|
| `cargo fmt --all --check` | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo test --workspace` | all pass, 0 failed |
| `cargo test -p mornfold-app deeplink_section_` | 3 passed |
| `cargo test -p mornfold-app` (unit) | 14 passed, including the aumid, spec, WAV-fallback and source-validation tests |
| `cargo test -p mornfold-core -- deeplink notifications_` | 6 + 7 passed |
| `cargo xwin check --target x86_64-pc-windows-msvc -p mornfold-app --tests` | success, no warnings (toast.rs, sound.rs and toast_loadxml.rs compile) |
| Bindings drift (`--test bindings`, then `git diff --exit-code ui/src/bindings.ts`) | clean. The test now also requires notifyTest, soundSettingsGet/Set, soundUnmute, notificationsMarkAllRead and navigate |
| `pnpm -C ui build`, `tsc --noEmit`, `biome ci .` | pass |
| `pnpm -C ui exec vitest run` | 51 passed |
| `grep -rn "std::process::Command\|ShellExecute\|open_url(\|block_on" src-tauri/src/deeplink.rs` | no output |
| `grep -c "tauri-winrt-notification\|tauri-plugin-notification" src-tauri/Cargo.toml` | 0 |
| Secret-pattern scan over crates, src-tauri, ui/src | no output |
| `bash scripts/ci-wait.sh` | exit 0: linux `success`, windows `success` on `7439d54` (first iteration, no fixes needed). The windows job log shows `toast_loadxml_custom_audio`, `toast_loadxml_silent` and `toast_loadxml_adversarial_title` passing against real WinRT |

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 2 - Correctness] Missing-WAV fallback**
- **Found during:** Task 1
- **Issue:** If `sounds/mornfold-ping.wav` cannot be resolved (bad resource layout, dev run without resources), strategy A would emit `<audio src="">` and strategy B would have nothing to play.
- **Fix:** `notifier::without_wav` uses the Windows default sound, or stays silent when sound is off or muted. A unit test covers it.
- **Commit:** 93bca31

**2. [Rule 1 - Race] `pending_nav` and the `ui_ready` flag share one lock**
- **Found during:** Task 2
- **Issue:** Suppose `navigate` reads `ui_ready == false` and `ui_ready` then runs (setting the flag and taking an empty slot) before `navigate` stores its request. The cold-start navigation would be lost.
- **Fix:** Both sides check or flip the flag while holding the `pending_nav` mutex.
- **Commit:** 7439d54

**3. [Rule 3 - Dev path] `register_all()` in debug Windows builds**
- Unbundled dev builds have no `mornfold:` registration, so toast clicks during a dev smoke would go nowhere. This runs only under `cfg(all(windows, debug_assertions))`; installed builds keep the NSIS registration.
- **Commit:** 7439d54

### Other notes

- The pure AUMID rule lives in `notifier::aumid_for` so it can be tested on Linux. `win/toast.rs` keeps the `POWERSHELL_AUMID` constant and the WinRT calls.
- `deeplink.rs` contains no `open_url(` text at all, so the plan's grep holds literally. The plugin's `on_open_url` is registered in `lib.rs`.
- `bindings.rs` checks the six new binding names.

## Known Stubs

- `deeplink.rs` `Authorized::Update` only logs and opens Ayarlar → Güncellemeler. Plan 01-16 adds the `Ready` branch that awaits `updater::install_ready`. No path reaches it earlier: act/update tokens exist only once plan 01-16 sends update toasts.
- `App.tsx` ignores `ui_ready`'s `Navigate` return value, and nothing listens to the `navigate` event yet. Plan 01-15 wires both, as the plan says.

## Threat Flags

None. The new surface is what the threat model describes: the protocol handler (T-01-14-01/04/07), toast XML (T-01-14-02), the AUMID (T-01-14-03) and strategy-B sound (T-01-14-05). Every `mitigate` disposition is implemented.

## Notes for downstream plans

- **01-15 (Bildirimler UI):**
  - Call `commands.uiReady()` and route on its non-null result.
  - Listen to `events.navigate`. For section `notifications`, refetch `queryKeys.sound`.
  - Use `notifyTest`, `soundSettingsGet`/`Set`, `soundUnmute` and `notificationsMarkAllRead`.
- **01-16 (updater):**
  - Send update toasts with `notifier::send(app, NotificationRequest { source: "updates", route: Route::Settings, buttons: vec![ButtonKind::RestartUpdate], .. })`.
  - Add the `Ready` branch in `deeplink::handle_url`'s `Authorized::Update` arm.
- **Owner smoke S-6 (Win11, installed build):**
  - The test toast shows the Mornfold name and icon and plays the ping (strategies A and B).
  - Clicking the body or "Aç" opens Ayarlar, both while running and from a closed app.
  - "Sessize al" mutes for 1 hour.
  - Pasting `mornfold://act/mute?n=…&for=1h` into Win+R a second time, or with a made-up id, does nothing.
  - The tray dot clears when the window opens.

## Self-Check: PASSED

All 6 created files exist; commits 93bca31 and 7439d54 are on `ccr-e73457d9-wk20wi`, and CI is green on 7439d54.
