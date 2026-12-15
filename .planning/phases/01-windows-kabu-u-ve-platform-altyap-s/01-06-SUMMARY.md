---
phase: 01-windows-kabu-u-ve-platform-altyap-s
plan: 06
subsystem: vault
tags: [vault, aes-gcm, credential-manager, keyring-core, masking, redaction, reqwest, wiremock, SHELL-07]
requires:
  - 01-01 (platform::{MasterKey, KeyProvider, KeyProviderError}, state::VaultStatus, clock, db, CoreError, vault_meta/secrets tables)
provides:
  - vault::{Vault, SecretMeta, VaultError, MAX_NAME_CHARS, MAX_VALUE_BYTES}
  - vault::{KeyringKeyProvider (persistence=Local), FileKeyProvider (non-Windows dev), MemKeyProvider, KEYRING_SERVICE, KEYRING_USER}
  - vault::{KnownProvider, SecretTestResult, detect_provider, ProviderEndpoints, ProviderTester, TEST_TIMEOUT}
  - masking::{mask, redact_text}
affects: [01-12 (shell vault wiring + Credential Manager store + bindings contract test), UI key settings (S-9)]
tech-stack:
  added: []
  patterns:
    - "Envelope encryption: AES-256-GCM per row, random 96-bit nonce, AAD mornfold:secret:v1:{id}:{key_version}"
    - "KCV state machine (Unlocked/KeyLost/KeyMismatch/Unavailable); never regenerate over existing data"
    - "Write-only vault API; the one plaintext read path (get_for_connector) is core-internal"
    - "Provider key tests in core only: fixed HTTPS table, no redirects, sensitive headers, result type carries no text"
    - "Runtime-assembled provider-shaped sample keys in tests (secret-scanner safe)"
key-files:
  created:
    - crates/mornfold-core/src/vault/crypto.rs
    - crates/mornfold-core/src/vault/store.rs
    - crates/mornfold-core/src/vault/providers.rs
    - crates/mornfold-core/src/vault/testers.rs
    - crates/mornfold-core/tests/masking.rs
    - crates/mornfold-core/tests/vault.rs
    - crates/mornfold-core/tests/canary.rs
    - crates/mornfold-core/tests/testers.rs
  modified:
    - crates/mornfold-core/src/vault/mod.rs
    - crates/mornfold-core/src/masking.rs
decisions:
  - "mask(): values under 6 chars show only the dots (no last-2), so a tiny value is never mostly revealed; 6..11 chars keep the planned dots + last 2"
  - "KeyringKeyProvider::without_modifiers exists (#[doc(hidden)]) because keyring-core's mock store rejects every entry modifier; production uses new() with persistence=Local"
  - "FileKeyProvider is #[cfg(not(windows))] in core itself, not only at the shell call site"
  - "Key present + no KCV row + existing secrets: unlock only if the key decrypts the oldest secret row (then write the KCV), else KeyMismatch"
  - "Test-only ProviderTester constructors call .no_proxy() so loopback wiremock traffic never goes through an environment proxy; the production constructor keeps reqwest's default (system) proxy handling"
  - "Secret names are trimmed before validation and storage"
  - "tests/testers.rs installs one global capturing subscriber (OnceLock) instead of set_default, because tracing's callsite-interest cache races with thread-scoped dispatchers under parallel tests"
metrics:
  duration: "~35 min"
  completed: 2026-12-15
  tasks: 3
  files: 10
---

# Phase 1 Plan 06: Vault, masking and provider key testers Summary

`mornfold-core` now has an envelope-encrypted secret vault. Values are stored only as AES-256-GCM ciphertext in SQLite, under a master key held by a `KeyProvider` (Credential Manager with `persistence=Local` once plan 01-12 wires it). A KCV state machine detects a lost or mismatched key and never regenerates over existing data. The crate also has D-15 masking and regex-free log redaction, and D-17 provider key testers (reqwest + rustls, fixed HTTPS hosts, no redirects) that are fully mocked with wiremock on Linux.

## What was built

- **Task 1 (masking):** `mask()` keeps the single longest known prefix plus at most the last 4 characters (`sk-ant-••••a1b2`), with no fallback to a shorter prefix. `redact_text()` hides:
  - provider tokens after a known prefix (at word boundaries, 8+ token chars);
  - `Bearer` tokens;
  - the values of `Authorization`, `x-api-key` and `x-goog-api-key` headers (case-insensitive, up to end of line or a quote).

  It returns `Cow::Borrowed` when nothing matched. No new dependencies; `Cargo.toml` is unchanged.
- **Task 2 (vault):**
  - `crypto.rs`: seal/open with AAD and the KCV (`mornfold-kcv`, AAD `mornfold:kcv:v1`).
  - `store.rs`: all SQL, static statements with binds only.
  - `providers.rs`: `KeyringKeyProvider`, `FileKeyProvider` (base64, 0600, temp-file then rename, loud warning) and `MemKeyProvider`.
  - `mod.rs`: `Vault` with `open` (never fails), `status`, `list`, `set` (trim, validate, mask, upsert by name keeping the ULID id), `delete`, `get_for_connector` (doc: MUST NOT be exposed over IPC), `reset`, plus a shared private `decrypt_row`.
  - Keyring errors are turned into text without the `BadEncoding`/`BadDataFormat` blobs, so a stored key can never reach an error string.
- **Task 3 (testers):** `detect_provider` uses strict prefix rules. OpenAI is limited to `sk-proj-`/`sk-svcacct-`/`sk-admin-` and legacy `sk-` + 48 alphanumerics; Gemini is `AIza` + 35 chars. Values must be printable ASCII without spaces.
  - `ProviderTester` holds one client with `Policy::none()`, a 10 s timeout, a 5 s connect timeout, the `Mornfold` user agent, and `https_only` in production.
  - Each request goes to its provider's endpoint with the key in a `set_sensitive(true)` header. Gemini uses `x-goog-api-key`, never the query string.
  - Status mapping:
    - 2xx: `Valid`.
    - 400, 401, 403: `Invalid`.
    - Any other status (3xx, 404, 429, 5xx): `Unreachable{Some}`.
    - Transport error or timeout: `Unreachable{None}`.
    - Slack: verdict from the `ok`/`error` JSON body.
  - `Vault::test_saved` decrypts in core and returns only the `SecretTestResult`.

## Verification

| Check | Result |
|---|---|
| `cargo test -p mornfold-core --test masking` | 17 passed (all `masking_*`) |
| `cargo test -p mornfold-core --test vault` | 14 passed (all `vault_*`, includes `vault_trims_value`, `vault_keyring_provider_mock_roundtrip`) |
| `cargo test -p mornfold-core --test canary` | `canary_no_plaintext` passed (DB, WAL, SHM before and after checkpoint; TRACE logs; Debug/serde of SecretMeta; Display/Debug of 6 VaultErrors) |
| `cargo test -p mornfold-core --test testers` | 16 passed (14 `testers_*` + `testers_result_serialization_contract` + `vault_test_saved`); 5 consecutive full runs stable |
| `cargo test -p mornfold-core` (whole crate) | all green, including the 8 foundation tests |
| `cargo clippy -p mornfold-core --all-targets -- -D warnings` | clean |
| `cargo fmt --all --check` | clean |
| `cargo xwin check --target x86_64-pc-windows-msvc -p mornfold-core` | success |
| Acceptance greps (crypto AAD/Aes256Gcm, no Debug derive in crypto.rs, providers `"persistence"`/`"Local"`/`NoEntry`, "MUST NOT be exposed", `#[doc(hidden)]` on both `with_endpoints*`, `.trim()`, `Policy::none`, `set_sensitive(true)`, endpoints, no `?key=`, single `NotTestable` return, only `get_for_connector` returns `SecretString`) | all pass |
| Secret-pattern grep over `crates/` | no matches |

## Commits

| Task | Commit | Message |
|---|---|---|
| 1 RED | 38bfb45 | test(01-06): add failing masking and redaction tests |
| 1 GREEN | f9d082f | feat(01-06): implement mask() and redact_text() (D-15) |
| 2 RED | 9ef3db5 | test(01-06): add failing vault state-machine and canary tests |
| 2 GREEN | 3cf875b | feat(01-06): envelope-encrypted vault with KCV state machine and key providers |
| 3 RED | 2b1c74e | test(01-06): add failing provider key tester tests (wiremock) |
| 3 GREEN | 811f8e7 | feat(01-06): provider key testers and Vault::test_saved (D-17) |

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 3 - Blocking] keyring-core mock store rejects entry modifiers**
- **Found during:** Task 2 (expected, per the plan and the previous-run lesson).
- **Issue:** `mock::Store::build` returns `NotSupportedByStore` for any non-empty modifier map, so `KeyringKeyProvider::new` (persistence=Local) cannot run against the mock.
- **Fix:** added `#[doc(hidden)] KeyringKeyProvider::without_modifiers(service, user)`, documented as test-only. The mock round-trip test uses it. The same test also asserts that `new()` reports an error against the mock.
- **Commit:** 3cf875b

**2. [Rule 1 - Bug] Flaky log-capture in the tester leak test**
- **Found during:** Task 3.
- **Issue:** `testers_result_never_contains_key` used `tracing::subscriber::set_default`. When the tests ran in parallel, tracing's per-callsite interest cache sometimes dropped the tester's debug events, so the "logs contain provider" check failed intermittently. It passed when run alone.
- **Fix:** `tests/testers.rs` now installs one global capturing subscriber through a `OnceLock`, called from the `endpoints()` helper before any tester runs. The leak assertion now covers the logs of every test in that binary (stronger than before). Five consecutive full runs passed.
- **Commit:** 811f8e7

### Additions within plan scope (Rule 2)

- `mask()`: values under 6 characters show only the dots. The planned "last 2" would otherwise reveal most of a 1-5 character value. 6-11 characters behave exactly as planned (`short-a1` gives `••••a1`).
- `detect_provider` only accepts printable ASCII with no spaces, and a non-empty remainder after the prefix. This way a header can never be built from unexpected bytes, and a bare prefix is never sent.
- Test-only tester constructors use `.no_proxy()`, so loopback test traffic (carrying sample keys) never goes through an environment proxy.
- The vault handles one extra open state: a key is present and secrets exist, but there is no KCV row. It checks the key against the oldest row before writing a KCV, instead of trusting it blindly.
- Extra tests beyond the bullets: `vault_key_lost_when_only_meta_exists`, `vault_delete_and_not_found`, `vault_constants`, `testers_result_serialization_contract`, plus masking redaction edge cases.

## TDD Gate Compliance

Every task has a `test(...)` RED commit followed by a `feat(...)` GREEN commit (38bfb45 → f9d082f, 9ef3db5 → 3cf875b, 2b1c74e → 811f8e7). Each RED state was observed as a compile failure, because the API under test did not exist yet. No REFACTOR commits were needed.

## Notes for downstream plans

- **01-12 (shell):**
  - Call `keyring_core::set_default_store(windows_native_keyring_store::Store::new()?)` before `KeyringKeyProvider::new(KEYRING_SERVICE, KEYRING_USER)`.
  - On non-Windows, use `FileKeyProvider::new(app_data/"dev-master.key")`. It only exists under `cfg(not(windows))`.
  - Never expose `get_for_connector`.
  - IPC can map directly to `list`, `set`, `delete`, `reset`, `test_saved`, and `ProviderTester::test` for unsaved values.
  - `SecretTestResult` serializes as `{"kind": "...", "provider": "...", "httpStatus": ...}`.
- **01-09 (specta export):** `SecretMeta.updated_at_ms` is `i64`. This is covered by the planned `BigIntExportBehavior::Number`.
- The secret-pattern grep over the whole repo still matches example values that were already in `.planning/phases/.../01-03-PLAN.md` and `01-06-PLAN.md` at the base commit. Those files were not touched here. Nothing under `crates/` and no file from this plan matches.

## Known Stubs

None.

## Threat Flags

None. The only new network surface is the D-17 provider test client. It is fully covered by T-01-06-09/10/11 in the plan's threat model.

## Self-Check: PASSED

All 10 created/modified files exist; commits 38bfb45, f9d082f, 9ef3db5, 3cf875b, 2b1c74e and 811f8e7 are present on the worktree branch.
