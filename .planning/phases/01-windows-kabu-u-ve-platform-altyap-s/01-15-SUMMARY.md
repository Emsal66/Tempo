---
phase: 01-windows-kabu-u-ve-platform-altyap-s
plan: 15
subsystem: ui-notifications
tags: [react, tanstack-query, zustand, tauri-events, toast-navigation, settings, vitest]
requires:
  - phase: 01-11
    provides: lib/ipc unwrap + queryKeys.sound, state/nav useNav, Panel, Switch, SettingsPage section stack, test/mockIpc
  - phase: 01-13
    provides: lib/events useStatusEvents mounted in App
  - phase: 01-14
    provides: events.navigate, uiReady() -> Navigate | null, notifyTest, soundSettingsGet/Set, soundUnmute, notificationsMarkAllRead
provides:
  - ui/src/lib/events.ts applyNavigate + useNavigateEvents (and sound invalidation in useStatusEvents)
  - App.tsx cold-start navigation from the ui_ready result
  - ui/src/routes/settings/NotificationsSection.tsx (Ayarlar → Bildirimler)
  - state/nav.ts isSettingsSection + seq counter
affects: [01-16, 01-17, phase-02-connectors]
tech-stack:
  added: []
  patterns:
    - "Shell navigation (warm Navigate event and cold ui_ready result) goes through one applyNavigate(nav, queryClient): closed Route enum to page, unknown section ids dropped"
    - "Rust-side state changes the UI cannot observe (toast mute) are picked up by invalidating queryKeys.sound on Navigate→notifications and on every StatusChanged (only active queries refetch)"
    - "useNav().seq bumps on every goTo so a repeated activation of the same section scrolls again"
    - "Settings sections use optimistic setQueryData in onMutate, restore on error, and write the shell's returned value on success"
key-files:
  created:
    - ui/src/routes/settings/NotificationsSection.tsx
    - ui/src/test/navigate.test.tsx
    - ui/src/test/notifications.test.tsx
  modified:
    - ui/src/lib/events.ts
    - ui/src/App.tsx
    - ui/src/routes/SettingsPage.tsx
    - ui/src/state/nav.ts
    - ui/src/test/mockIpc.ts
key-decisions:
  - "applyNavigate validates Navigate.section against the known SettingsSection list (isSettingsSection); an unknown id opens Ayarlar at the top instead of being passed to getElementById"
  - "nav store gains a seq counter so a second toast click for the same section re-scrolls (section alone would not change)"
  - "Sound changes are optimistic with rollback, like Genel's autostart switch; the shell's returned SoundSettings is written back on success"
  - "Missing SoundSettings fields are normalized to the core SoundSettings::default (enabled, toastAudio, {}, null) before any write, so every set sends the full shape"
patterns-established:
  - "Pages/sections reached from toasts read their target via useNav().section and get scrolled by SettingsPage; new sections only need an id in SECTIONS"
requirements-completed: [SHELL-05, SHELL-08]
duration: ~20min (plus CI wait)
completed: 2026-12-15
---

# Phase 1 Plan 15: Toast navigation and the Bildirimler settings section Summary

**Toast clicks now land where they should. A warm activation arrives as the `navigate` event and a cold start returns its target from `ui_ready`; both go through `applyNavigate`, which maps the closed `Route` enum to Durum/Ayarlar and scrolls to a known section. Ayarlar → Bildirimler sends a test toast and controls the sound globally, by strategy (S-7 switch) and per source. It shows a mute set from the toast with "Sesi şimdi aç", and marks all notifications read when it opens, so the tray dot clears.**

## Performance

- **Duration:** ~20 min (plus CI wait)
- **Tasks:** 2 (2 test + 2 feat commits, TDD)
- **Files:** 3 created, 5 modified

## Accomplishments

- **`lib/events.ts`:**
  - `applyNavigate(nav, queryClient)`: `"settings"` → Ayarlar, `"status"`/`"home"` → Durum. The section is kept only if `isSettingsSection` accepts it. For `notifications` it calls `invalidateQueries({ queryKey: queryKeys.sound })`, because the toast's "Sessize al" arm saves the mute in Rust before it navigates.
  - `useNavigateEvents()` listens to `events.navigate` and cleans up correctly even if the component unmounts before the listener has registered.
  - `useStatusEvents()` still writes the snapshot into `queryKeys.status`, and now also invalidates `queryKeys.sound`. A mute made while Bildirimler is already open therefore shows up too.
- **`App.tsx`:**
  - Mounts `useNavigateEvents()` next to `useStatusEvents()`.
  - The one-time `uiReady()` call now unwraps its result and applies a non-null pending route (cold start, D-08).
- **`SettingsPage.tsx`:** scrolls the section into view whenever `section` or `seq` changes. Bildirimler sits between Genel and Anahtarlar.
- **`state/nav.ts`:** adds `isSettingsSection()` and a `seq` counter that every `goTo` increments.
- **`NotificationsSection.tsx`** (section id `notifications`):
  - **Test toast:** a primary "Test bildirimi gönder" button calls `notifyTest`. On success, "Test bildirimi gönderildi" fades in, inside a `role="status"` element.
  - **Sound:** a "Bildirim sesi" switch with its hint.
  - **Strategy:** a "Ses yöntemi" radiogroup, built as a segmented control from native radios: `toastAudio` / `appPlayback`.
  - **Per source:** "Kaynak bazında ses" switches for Sistem and Güncellemeler. A missing key counts as on.
  - **Mute:** "Sessiz · bitiş: HH:MM" (`formatTimeTr`) with "Sesi şimdi aç", which calls `soundUnmute`. A timer re-renders the section when the mute ends, so the row disappears by itself.
  - **Mark read:** `notificationsMarkAllRead()` runs once per mount, guarded by a ref so StrictMode's double effect doesn't repeat it.
  - Errors are shown through `errors.generic`.
- **`test/mockIpc.ts`:** defaults for `sound_settings_get`, `notifications_mark_all_read` and `notify_test`, so any test that renders the whole Ayarlar page gets realistic replies.

## Task Commits

1. **Task 1 RED:** `6cb0cf1` test(01-15): add failing toast navigation tests
2. **Task 1 GREEN:** `8de525d` feat(01-15): route toast activations via Navigate event and ui_ready result
3. **Task 2 RED:** `694f613` test(01-15): add failing Bildirimler section tests
4. **Task 2 GREEN:** `b59147c` feat(01-15): add Ayarlar Bildirimler section with sound controls and mark-read on open

## Verification

| Check | Result |
|---|---|
| `vitest run src/test/navigate.test.tsx` | 10 passed, including `navigate_invalidates_sound`, `status_changed_invalidates_sound`, pending-on-ready (route and null) and scroll |
| `vitest run src/test/notifications.test.tsx` | 10 passed, including `notifications_mute_from_toast_visible` and `notifications_marks_all_read_on_open` |
| `vitest run src/test/status.test.tsx` | still passes (`status_live_update` still sees a single `status_get`) |
| `pnpm -C ui exec vitest run` (all, with i18n guard and bindings contract) | 71 passed, 8 files |
| `tsc --noEmit`, `biome ci .`, `pnpm -C ui build` | pass |
| `cargo fmt --all --check` | clean |
| Bindings drift (`--test bindings`, then `git diff --exit-code ui/src/bindings.ts`) | clean (no Rust changes) |
| `grep invalidateQueries({ queryKey: queryKeys.sound })` in `events.ts` | 2 (applyNavigate, status handler) |
| `dangerouslySetInnerHTML` in ui/src | none |
| Secret-pattern scan over crates, src-tauri, ui/src | no output |
| `bash scripts/ci-wait.sh` | exit 0: linux `success`, windows `success` on `b59147c` (first iteration, no fixes needed) |

## TDD Gate Compliance

Each task has a `test(...)` commit followed by a `feat(...)` commit. Task 1's RED run had 8 failing tests. The 2 tests that passed (`null` result keeps Durum, scroll when `section` changes) cover behaviour that existed before this plan. Task 2's RED run failed at import because the module did not exist yet. No refactor commits were needed.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 1 - Bug] A repeated toast click for the same section did not scroll again**
- **Found during:** Task 1
- **Issue:** `SettingsPage` only scrolled when `section` changed. Suppose the user is on Ayarlar → Bildirimler, scrolls away, and clicks a toast for Bildirimler again: the page did not move.
- **Fix:** `useNav` gains `seq`, which every `goTo` increments, and the scroll effect now depends on it. This adds `state/nav.ts`, which the plan did not list. Covered by the test "a repeated activation of the same section scrolls again".
- **Commit:** 8de525d

**2. [Rule 2 - Correctness/Threat T-01-15-01] Navigate section validated in the UI**
- **Issue:** `Navigate.section` is `string | null` in the bindings, but the nav store only accepts `SettingsSection` values.
- **Fix:** `isSettingsSection()` filters the value, so an unknown id opens the page at the top. Covered by the test "an unknown section opens the page without a section".
- **Commit:** 8de525d

**3. [Rule 3 - Test infra] mockIpc defaults for the new commands**
- **Issue:** The whole Ayarlar page now calls `sound_settings_get` and `notifications_mark_all_read`. Without defaults the mock answered `null`.
- **Fix:** Added realistic defaults to `test/mockIpc.ts` (not in the plan's file list).
- **Commit:** b59147c

### Other notes

- `SettingsPage.tsx` already had the `scrollIntoView` effect from plan 01-11. This plan only added the `seq` dependency and the new section.
- In the cold-start sound test, the `ui_ready` reply is held back until the probe query has loaded. TanStack Query doesn't cancel and refetch a first fetch that is still in flight (a query with no data yet). In the real app this doesn't matter, because Bildirimler mounts only after the page switch and so fetches fresh.
- The section was not checked visually on Linux: there is no Playwright harness in the repo yet. Its look (segmented strategy control, mute row animation) is covered by the owner's Windows smoke runs S-6 and S-7.

## Known Stubs

None. Every control is backed by a plan 01-14 command.

## Threat Flags

None. The only new surface is UI reading the shell's Navigate payloads and calling existing commands, which T-01-15-01..03 cover. All three are mitigated: closed Route enum plus a section allowlist; the UI sends only the normalized `SoundSettings` shape with the `KNOWN_SOURCES` keys; text is rendered as React nodes only.

## Notes for downstream plans

- **01-16 / 01-17 (updates):** add `{ key: "updates", Component: UpdatesSection }` to `SECTIONS` in `SettingsPage.tsx`. A Navigate to `{ route: "settings", section: "updates" }` already maps there and scrolls. If update state that the toast flow changes needs refreshing, add an invalidation for `section === "updates"` in `applyNavigate`.
- **Owner smoke S-6 / S-7:**
  - Clicking the test toast body or "Aç", whether the app is running or closed, opens Ayarlar scrolled to Bildirimler.
  - "Sessize al" makes "Sessiz · bitiş: HH:MM" appear right away.
  - Switching "Ses yöntemi" to "Uygulama kendisi çalsın" changes the playback strategy.

## Self-Check: PASSED

All 3 created files exist; commits 6cb0cf1, 8de525d, 694f613 and b59147c are on `ccr-e73457d9-wk20wi`, and CI is green on b59147c.
