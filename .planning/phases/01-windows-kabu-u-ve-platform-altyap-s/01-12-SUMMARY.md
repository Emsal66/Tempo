---
phase: 01-windows-kabu-u-ve-platform-altyap-s
plan: 12
subsystem: vault-shell-ui
tags: [tauri, vault, credential-manager, keyring-core, ipc, tauri-specta, logging, redaction, react, react-query, vitest, ci]
requires:
  - phase: 01-06
    provides: core Vault (envelope encryption, KCV state machine), ProviderTester, KeyringKeyProvider / FileKeyProvider, masking::redact_text
  - phase: 01-09
    provides: AppState, AppError, ipc::builder / export_bindings, tauri-plugin-log builder
  - phase: 01-10
    provides: CI workflow (linux + windows-2025) and scripts/ci-wait.sh
  - phase: 01-11
    provides: lib/ipc.ts (unwrap, queryKeys.secrets/vault), Panel, SettingsPage section stack, test/mockIpc.ts
provides:
  - src-tauri/src/vault_rt.rs (Credential Manager store selection on Windows, dev key file elsewhere, Unavailable fallback, single ProviderTester)
  - Write-only secrets IPC: secrets_list, secrets_set, secrets_delete, secrets_test, secrets_test_saved, vault_status, vault_reset
  - AppState.vault / AppState.tester
  - src-tauri/src/logging.rs (format_line + timestamp) wired into tauri-plugin-log .format()
  - core ProviderTester::unavailable() (no-client tester)
  - Ayarlar → Anahtarlar section (KeysSection.tsx)
  - bindings contract test locking the no-read rule
affects: [01-13, 01-14, 01-15, 01-16, 01-17, phase-02-connectors]
tech-stack:
  added: []
  patterns:
    - "Secret-bearing commands take value: String and move it into SecretString immediately; only ids/names/result kinds are logged"
    - "UI secret values live only in component useState; secret commands are called directly (no useMutation variables) so nothing lands in React Query"
    - "Every log record is formatted by logging::format_line (redact_text on target and message)"
    - "Contract test over the generated bindings.ts (Vite ?raw import) guards the SHELL-07 IPC surface"
key-files:
  created:
    - src-tauri/src/vault_rt.rs
    - src-tauri/src/commands/secrets.rs
    - src-tauri/src/logging.rs
    - src-tauri/tests/credman.rs
    - src-tauri/tests/logging.rs
    - ui/src/routes/settings/KeysSection.tsx
    - ui/src/test/keys.test.tsx
    - ui/src/test/bindings.contract.test.ts
  modified:
    - src-tauri/src/lib.rs
    - src-tauri/src/state.rs
    - src-tauri/src/ipc.rs
    - src-tauri/src/commands/mod.rs
    - src-tauri/tests/bindings.rs
    - ui/src/bindings.ts
    - ui/src/routes/SettingsPage.tsx
    - ui/src/test/mockIpc.ts
    - crates/mornfold-core/src/vault/testers.rs
    - crates/mornfold-core/tests/testers.rs
key-decisions:
  - "AppState gets vault/tester through AppState::new(pool, clock, startup, vault, tester) rather than a struct literal, keeping the constructor the single construction point"
  - "If windows_native_keyring_store::Store::new() or the app data dir fails, the vault opens with an always-Unavailable key provider so the app starts and the UI shows vault.unavailable"
  - "If ProviderTester::new() fails, the shell uses the new core ProviderTester::unavailable(): unknown keys stay NotTestable, known keys report Unreachable { httpStatus: null }, nothing is sent"
  - "Log lines keep the plugin's default shape: [YYYY-MM-DD][HH:MM:SS][LEVEL][target] message, with the timestamp from jiff (local zone)"
  - "Vault reset confirm is an inline alertdialog inside the banner (no dialog primitive exists yet)"
  - "Add/change share one always-visible form; Değiştir remounts it with the name prefilled, an empty value and focus on the value field"
patterns-established:
  - "Provider-shaped test values are assembled at runtime from split pieces in Rust and TS tests"
requirements-completed: [SHELL-07, SHELL-08]
duration: 33min
completed: 2026-12-15
---

# Phase 1 Plan 12: Vault wiring, write-only secrets IPC, log redaction and Anahtarlar section Summary

**The vault master key now lives in Windows Credential Manager (`persistence=Local`). The IPC is write-only: seven commands, and `secrets_test_saved` tests a stored key inside core and returns only the result. Every log line goes through `redact_text`. The new Ayarlar → Anahtarlar section shows saved keys masked and tests each key before saving, with an explicit "Yine de kaydet" override. Linux and windows-2025 CI are green, and `credman_roundtrip` really ran on Windows.**

## Performance

- **Duration:** ~33 min
- **Started:** 2026-12-15T11:25Z
- **Completed:** 2026-12-15T11:58Z
- **Tasks:** 2 (4 TDD commits)
- **Files created/modified:** 8 created, 10 modified

## Accomplishments

- `vault_rt::init` sets `windows_native_keyring_store::Store::new()` as keyring-core's default store. It opens the vault with `KeyringKeyProvider::new(KEYRING_SERVICE, KEYRING_USER)` on Windows and with `FileKeyProvider(app_local_data_dir/dev-master.key)` elsewhere, which logs a warning. It logs only the resulting `VaultStatus` and builds one core `ProviderTester`. `setup` calls it through `block_on`. No `block_on` appears in `vault_rt.rs` or `secrets.rs`.
- There are seven typed commands, registered in `ipc::builder()` and exported to `ui/src/bindings.ts`. No command calls `get_for_connector`. `VaultError::NotFound` maps to `AppError::NotFound` and every other error to `AppError::Vault`.
- `logging::format_line` runs `redact_text` on both target and message, and is wired into the log builder with `.format(...)`. `reqwest`, `hyper`, `hyper_util` and `rustls` are capped at Warn.
- Anahtarlar section:
  - Each row shows the name, the masked hint in monospace, a relative "Güncellendi" time and three buttons: Değiştir, Sil (direct, D-16) and Test et (`secretsTestSaved({ id })`, with the result shown inline in that row).
  - The form uses `type="password"` with autocomplete, spellcheck, autocorrect and autocapitalise turned off. Client-side validation mirrors the core limits.
  - Submit tests first. Valid and NotTestable keys are saved; Invalid and Unreachable keys show a warning, and the user then picks "Yine de kaydet" or "Vazgeç".
  - For KeyLost and KeyMismatch, a banner offers "Kasayı sıfırla" behind an Evet/Hayır confirm. Unavailable shows a banner with no reset action.
- CI on HEAD `4e0ce13`: linux success, windows success. The Windows job log shows `test credman_roundtrip ... ok`. The release `Mornfold.exe --minimized` smoke run logged `[INFO][mornfold_app_lib::vault_rt] kasa durumu: Unlocked`, so the Credential Manager path works in the real binary.

## Task Commits

1. **Task 1 RED: log redaction + Credential Manager tests:** `937b867` (test)
2. **Task 1 GREEN: vault/tester wiring, secrets commands, redacting logger:** `e7f8f87` (feat)
3. **Task 2 RED: Anahtarlar tests + bindings contract:** `6ce676a` (test)
4. **Task 2 GREEN: Anahtarlar section:** `4e0ce13` (feat)

## Files Created/Modified

- `src-tauri/src/vault_rt.rs`: picks the key store, opens the vault, builds the tester, and falls back to Unavailable when no store can be set up
- `src-tauri/src/commands/secrets.rs`: the seven secrets and vault commands, with the SHELL-07 rule comment at the top
- `src-tauri/src/logging.rs`: `format_line` and `timestamp`
- `src-tauri/src/lib.rs`: module wiring, `block_on(vault_rt::init(...))` in `setup`, and the redacting `.format` plus `level_for` caps
- `src-tauri/src/state.rs`: adds the `vault` and `tester` fields
- `src-tauri/src/ipc.rs`, `src-tauri/src/commands/mod.rs`: register the new commands
- `src-tauri/tests/credman.rs` (`#![cfg(windows)]`), `src-tauri/tests/logging.rs`, and `src-tauri/tests/bindings.rs` (now also checks the new command names)
- `crates/mornfold-core/src/vault/testers.rs`: `client` is now `Option<Client>` and `ProviderTester::unavailable()` is added; test `testers_unavailable_never_sends`
- `ui/src/routes/settings/KeysSection.tsx` and `ui/src/routes/SettingsPage.tsx` (Anahtarlar is added after Genel)
- `ui/src/test/keys.test.tsx` (15 tests), `ui/src/test/bindings.contract.test.ts` (7 tests), and `ui/src/test/mockIpc.ts` (defaults for `vault_status` and `secrets_list`)

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 2 - Missing functionality] Core `ProviderTester::unavailable()`**
- **Found during:** Task 1
- **Issue:** The plan asks for a fallback tester whose `test` returns `Unreachable { http_status: None }` when `ProviderTester::new()` fails. `AppState.tester` is `Arc<ProviderTester>`, and core offered no way to build a tester without a working HTTP client.
- **Fix:** `client` became `Option<Client>`, and `unavailable()` builds a tester with no client. `test()` still returns `NotTestable` for unknown keys and returns `Unreachable { http_status: None }` for known keys when no client exists. `request()` now takes the client explicitly. Added test `testers_unavailable_never_sends`.
- **Files modified:** crates/mornfold-core/src/vault/testers.rs, crates/mornfold-core/tests/testers.rs
- **Commit:** e7f8f87

**2. [Rule 3 - Blocking] The contract test reads `bindings.ts` via Vite `?raw` instead of `node:fs`**
- **Found during:** Task 2
- **Issue:** `ui/tsconfig.json` has `types: ["vite/client"]` only and `@types/node` is not installed, so a `node:fs` import would fail `tsc --noEmit`. Adding a package is excluded from auto-fixes.
- **Fix:** `import source from "../bindings.ts?raw"`, the same mechanism the i18n guard already uses. It reads the same file text.
- **Commit:** 6ce676a

**3. [Rule 3 - Blocking] Two acceptance greps could not both pass**
- The criterion "`grep -rn reqwest src-tauri/Cargo.toml src-tauri/src` prints nothing" conflicts with "`lib.rs` contains `level_for(\"reqwest\"`". The `level_for` line is the only match. `src-tauri/Cargo.toml` has no reqwest dependency and the shell has no HTTP code, so the threat T-01-12-08 is still fully mitigated. A doc comment in `vault_rt.rs` was reworded so that file no longer matches either grep, and the `block_on` grep is likewise clean.

**4. [Rule 2] `mockIpc.ts` defaults gained `vault_status: "Unlocked"` and `secrets_list: []`**
- SettingsPage now renders KeysSection, so the existing Genel tests needed sane defaults for the new queries.

### Other notes

- The credman test makes a unique user name from the system time in nanoseconds plus the process id, not from a ULID. `src-tauri` has no `ulid` dependency, and adding one was out of scope.
- `AppState` is still built through `AppState::new(...)`, which now also takes `vault` and `tester`.

## TDD Gate Compliance

- Task 1: RED `937b867` failed to compile (no `logging` module), then GREEN `e7f8f87`.
- Task 2: RED `6ce676a`. `keys.test.tsx` failed (the KeysSection module did not exist). `bindings.contract.test.ts` passed already in RED, because it guards bindings that Task 1 had generated. A temporary mutation of `bindings.ts` (adding a `secretsReveal` command and a `value` field on SecretMeta) made 4 of its 7 tests fail, which shows the guard works. The file was then restored. GREEN `4e0ce13`.

## Verification

- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (including `logging_*`: 3 passed) and `cargo xwin check --target x86_64-pc-windows-msvc -p mornfold-app --tests`: all pass
- `pnpm -C ui build`, `tsc --noEmit`, `biome ci .` and `vitest run` (43 tests; keys + contract = 22): all pass
- The secret-scanning `git grep` gate printed nothing
- `bash scripts/ci-wait.sh` exited 0: linux and windows both succeeded on `4e0ce1310bf568caca6e604010328a3227b1f32c`. `credman_roundtrip` executed and passed on windows-2025, so no RESEARCH A6 `#[ignore]` was needed.

## Known Stubs

None.

## Threat Flags

None. All new surface (the secrets IPC, the Credential Manager entry and the log formatter) is covered by T-01-12-01..09.

## Issues Encountered

- The first background `ci-wait.sh` was started with too short a tool timeout (10 min) and was stopped while the Windows job was still running. Re-running it resumed polling the same HEAD, and it completed green.

## Next Phase Readiness

- Connectors (phase 2) can read secrets through `Vault::get_for_connector` inside core. The IPC surface stays write-only, and the contract test will flag any regression.
- Plans 01-13 through 01-17 add their fields and commands on top of `AppState::new` and `ipc::builder` in the same way.

## Self-Check: PASSED

All 8 created files exist; commits 937b867, e7f8f87, 6ce676a, 4e0ce13 are in history; CI green on 4e0ce13.
