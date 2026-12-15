---
phase: 01-windows-kabu-u-ve-platform-altyap-s
plan: 11
subsystem: ui
tags: [react, tauri, titlebar, mica, settings, autostart, react-query, zustand, motion, vitest]
requires:
  - phase: 01-02
    provides: tr.json i18n catalog, i18n guard test
  - phase: 01-03
    provides: mornfold-mark.svg (currentColor)
  - phase: 01-09
    provides: tauri-specta bindings (appInfo, uiReady, autostartGet/Set, openLogDir), window capabilities
provides:
  - Custom title bar (drag region, mark + name, Durum/Ayarlar segmented nav, min/max/close)
  - Two-page Phase 1 layout with animated page swap and one-shot ui_ready signal
  - ui/src/lib/ipc.ts (IpcError, unwrap, errorMessage, queryKeys)
  - ui/src/state/nav.ts (useNav: page, section, setPage, goTo)
  - Panel and Switch primitives
  - Ayarlar section stack (id anchors + scrollIntoView) with the Genel section
  - ui/src/test/mockIpc.ts (setupIpc, ipcCalls, callsOf, renderWithQuery)
affects: [01-12, 01-13, 01-15, 01-17, phase-02-dashboard]
tech-stack:
  added: []
  patterns:
    - "Typed command results: queryFn/mutationFn = async () => unwrap(await commands.x())"
    - "IPC test fake: setupIpc(overrides); an override that throws a plain object becomes a typed AppError result"
    - "Settings sections registered in SECTIONS array of SettingsPage, wrapped in <div id={key}>"
    - "Logo via CSS mask + bg-current so the currentColor SVG follows light/dark text colour"
key-files:
  created:
    - ui/src/lib/ipc.ts
    - ui/src/state/nav.ts
    - ui/src/components/TitleBar.tsx
    - ui/src/components/Panel.tsx
    - ui/src/components/Switch.tsx
    - ui/src/routes/StatusPage.tsx
    - ui/src/routes/SettingsPage.tsx
    - ui/src/routes/settings/GeneralSection.tsx
    - ui/src/test/mockIpc.ts
    - ui/src/test/layout.test.tsx
    - ui/src/test/settings-general.test.tsx
  modified:
    - ui/src/App.tsx
key-decisions:
  - "ui_ready guard is module-level in App.tsx; resetUiReadyGuard() is exported for tests only"
  - "autostart_set's returned (OS read-back) value overwrites the optimistic state; no refetch after success"
  - "Window control failures are logged to console, never surfaced as app exit; close() relies on the shell's CloseRequested hide (D-14)"
  - "MotionConfig reducedMotion=user wraps the app so page/switch animations respect OS reduced-motion"
patterns-established:
  - "renderWithQuery: StrictMode + fresh QueryClient with retries off for every component test"
  - "Each Vitest file calls afterEach(cleanup) itself"
requirements-completed: [SHELL-03, SHELL-08]
duration: 9min
completed: 2026-12-15
---

# Phase 1 Plan 11: Phase 1 window layout, title bar and Genel settings Summary

**Custom drag-region title bar over transparent Mica with Durum/Ayarlar navigation, a one-shot ui_ready signal, and an Ayarlar → Genel section whose autostart switch round-trips autostart_get/autostart_set with optimistic update and OS read-back.**

## Performance

- **Duration:** about 9 min
- **Completed:** 2026-12-15
- **Tasks:** 2 of 2 (TDD: RED and GREEN commits for each)
- **Files modified:** 12 (11 created, 1 modified)

## Accomplishments

- `TitleBar`: 40 px bar with `data-tauri-drag-region` on the bar and every non-interactive child. It shows the Mornfold mark and name, a centred pill nav (`aria-current="page"` on the active tab), and 46×40 Küçült / Büyüt (or Önceki boyut) / Kapat buttons. The maximised state comes from `isMaximized` and `onResized`. Close hovers `#C42B1C` and calls `getCurrentWindow().close()`.
- `App`: transparent full-height column (TitleBar plus a scrollable `max-w-3xl` main) with a 150 ms opacity/translate page transition (`AnimatePresence mode="wait"`). It calls `commands.uiReady()` exactly once, even under StrictMode or a remount.
- `StatusPage`: a "Sistem durumu" panel showing Sürüm and the version from `app_info` (`queryKeys.appInfo`).
- `SettingsPage`: an "Ayarlar" heading and a `SECTIONS` stack. Each section sits in `<div id={key}>` and scrolls into view when `useNav().section` changes.
- `GeneralSection`: the "Windows açılışında başlat" switch with its hint. It makes an optimistic `autostart_set`, keeps the OS read-back value on success, and on failure reverts and shows an inline `errors.generic`. It also has the "Log klasörünü aç" button (`open_log_dir`).
- `Switch`: `button role="switch" aria-checked aria-labelledby aria-describedby`, a 36×20 track, a spring thumb and the `#6D5DF5` accent.
- `lib/ipc.ts` (`IpcError`, `unwrap`, `errorMessage`, `queryKeys`) and `state/nav.ts` (`useNav`) are ready for plans 01-12, 01-13, 01-15 and 01-17 to reuse.

## Task Commits

1. **Task 1: IPC helpers, nav store, title bar, layout and Durum page**
   - `ce8cc7b`: test (RED), layout tests and the IPC mock helper
   - `a9427ab`: feat (GREEN), title bar, layout, IPC helpers, Durum page
2. **Task 2: Ayarlar page with Genel section**
   - `08a8966`: test (RED), Genel section tests
   - `42d62ee`: feat (GREEN), Switch, GeneralSection, section stack with scroll

## Verification

- `pnpm -C ui exec vitest run`: 21 tests pass across 3 files (layout 5, settings-general 7, i18n guard 9). There are no React act() or console warnings.
- `pnpm -C ui exec tsc --noEmit`: clean
- `pnpm -C ui exec biome ci .`: clean
- `pnpm -C ui build`: succeeds
- The CI gate (push plus the Windows runner) is deferred to the orchestrator, which pushes after merging the worktree.

## Decisions Made

- **ui_ready guard:** the flag is module-level, as the plan asks. Re-importing modules in Vitest would load a second React copy, so `App.tsx` exports `resetUiReadyGuard()` for tests instead.
- **Autostart state:** the value `autostart_set` returns is treated as authoritative (the shell reads the Run key back). A refetch after success could race the optimistic value, so the UI does not refetch.
- **Logo rendering:** the logo is drawn with a CSS `mask` plus `bg-current`, not `<img>`, so the `currentColor` SVG follows the light/dark text colour without adding an SVGR dependency.
- **Reduced motion:** `MotionConfig reducedMotion="user"` respects the OS reduced-motion setting.

## Deviations from Plan

The plan was executed as written, with these additions:

- `setupIpc` also defaults `plugin:window|is_maximized` to `false`, because the title bar queries it on mount.
- `mockIpc.ts` has two extra helpers, `callsOf(cmd)` and `renderWithQuery(ui)` (StrictMode plus a fresh QueryClient with retries off).
- `lib/ipc.ts` has an extra helper, `errorMessage(unknown)`, to format `errors.generic`.
- Two extra tests: the switch shows the OS read-back value when it differs from the requested value, and a section scrolls into view after `goTo("settings", "general")`.

## Known Stubs

- `ui/src/routes/StatusPage.tsx` shows only the version. Plan 01-13 adds health, last check, pause and runs, as the plan intends.
- `ui/src/routes/SettingsPage.tsx` registers only `general` in `SECTIONS`. Plans 01-12, 01-15 and 01-17 add Anahtarlar, Bildirimler and Güncellemeler.

## Threat Flags

None. The UI calls only the granted core window commands (minimize, toggle_maximize, is_maximized, close), the event listen/unlisten commands, and drag via `data-tauri-drag-region`. Error text is rendered as escaped React text nodes, with no `dangerouslySetInnerHTML`.

## Self-Check: PASSED

- All 12 key files exist on disk.
- Commits ce8cc7b, a9427ab, 08a8966 and 42d62ee are present in `git log`.
