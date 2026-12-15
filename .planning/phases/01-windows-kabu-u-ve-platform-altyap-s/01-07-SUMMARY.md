---
phase: 01-windows-kabu-u-ve-platform-altyap-s
plan: 07
subsystem: notifications-core
tags: [notifications, toast-xml, deep-link, security, sound, sqlite]
requires:
  - 01-01 (db::open_memory, settings::{get,set,KEY_SOUND}, CoreError, notifications table)
provides:
  - notify::deeplink::{Route, MuteDuration, ActAction, DeepLink, DeepLinkError, MAX_URL_LEN, parse}
  - notify::spec::{ToastSpec, ToastButton, ToastAudio}
  - notify::toast_xml::{toast_xml, MAX_BUTTONS, MAX_TITLE_CHARS, MAX_BODY_CHARS}
  - notify::{NotifyError, Notifier}
  - notify::store::{create, consume_token, mark_read, mark_all_read, unread_count, source_of, authorize, Authorized, TokenError, TOKEN_TTL_MS}
  - notify::sound::{SoundSettings, SoundStrategy, SoundPlan, KNOWN_SOURCES, decide, apply_mute, load, save, file_uri}
affects: [01-13, 01-14, 01-16, UI bindings (01-09 specta export)]
tech-stack:
  added: []
  patterns:
    - "Toast XML only via quick-xml Writer + push_attribute/BytesText (library escaping), never string formatting"
    - "Untrusted URL → allowlist parser (length cap before parse) → token authorization against SQLite"
    - "Single-use token = one atomic UPDATE … WHERE consumed_at IS NULL AND created_at >= now-TTL, classify only on 0 rows"
    - "Pure policy function (sound::decide) returning a plan the shell executes"
key-files:
  created:
    - crates/mornfold-core/src/notify/deeplink.rs
    - crates/mornfold-core/src/notify/spec.rs
    - crates/mornfold-core/src/notify/toast_xml.rs
    - crates/mornfold-core/src/notify/store.rs
    - crates/mornfold-core/src/notify/sound.rs
    - crates/mornfold-core/tests/deeplink.rs
    - crates/mornfold-core/tests/toast_xml.rs
    - crates/mornfold-core/tests/notifications.rs
    - crates/mornfold-core/tests/snapshots/toast_xml__toast_basic.snap
    - crates/mornfold-core/tests/snapshots/toast_xml__toast_silent.snap
    - crates/mornfold-core/tests/snapshots/toast_xml__toast_default_audio.snap
  modified:
    - crates/mornfold-core/src/notify/mod.rs
decisions:
  - "Deep-link notification ids are canonicalized to uppercase ULIDs at parse time so they match stored ids (Crockford base32 is case-insensitive)"
  - "Toast XML is emitted compact (no indentation) so no whitespace text nodes reach WinRT; snapshots are single-line"
  - "Notification ids are ULIDs derived from the injected now_ms (Ulid::from_datetime), so ids sort by the core clock, not the OS clock"
  - "sound::load falls back to defaults (with a warning) on unreadable JSON; SoundSettings uses #[serde(default)] so partial values load"
  - "apply_mute never shortens an existing longer mute (max of old and new until)"
  - "file_uri also handles the \\\\?\\ extended-length prefix and UNC paths, because Windows resource-path APIs can return them"
metrics:
  duration: "~25 min"
  completed: 2026-12-15
  tasks: 2
  files: 12
---

# Phase 1 Plan 07: Notification core (toast XML, deep links, tokens, sound) Summary

The platform-independent notification core now lives in `mornfold-core::notify` and is fully tested on Linux:
- toast XML is escaped by construction (quick-xml writer);
- `mornfold://` links go through an allowlist parser with a 512-byte cap applied before parsing;
- `act/*` links need a single-use notification token younger than 7 days, consumed atomically, and consuming it also marks the notification read;
- the sound policy (strategy A: toast audio, strategy B: app playback, global/per-source/mute) is a pure function.

The Windows shell (plan 01-14) only has to load the XML into WinRT and play the WAV when told to.

## What was built

**Task 1: deep links, toast spec and toast XML (D-08)**
- `deeplink.rs`:
  - `Route` (serde camelCase + `specta::Type`, `as_path()`), `MuteDuration` (`as_query()`, `as_ms()`), `ActAction`, `DeepLink::to_url()`.
  - `parse()` runs `Url::parse` and then enforces the allowlist by hand: scheme, no userinfo/port/fragment, host `open|act`, a per-host path allowlist, per-route allowed query keys, duplicate detection, and `Ulid::from_string` for `n`.
  - `MAX_URL_LEN = 512` is checked before parsing.
- `spec.rs`: `ToastSpec`, `ToastButton` and `ToastAudio` (Custom/Silent/Default).
- `toast_xml.rs`:
  - Emits `<toast launch=… activationType="protocol">`, then `<visual>`/`<binding template="ToastGeneric">` with two `<text>` nodes, `<audio>` according to `ToastAudio`, and `<actions>` holding at most 2 protocol `<action>`s. `<actions>` is omitted when there are no buttons.
  - Strips C0 controls (keeps tab and newline) and U+FFFE/U+FFFF.
  - Truncates by character count with a trailing "…": title 128, body 512, button label 40.
- `mod.rs`: `NotifyError` (Turkish messages, matching `CoreError`), the `Notifier` trait, the submodule declarations and re-exports. `parse` is re-exported as `parse_deeplink`.

**Task 2: notification store and sound model (D-09, D-10)**
- `store.rs`:
  - `create` returns a ULID id.
  - `consume_token` is a single `UPDATE notifications SET consumed_at = ?1, read_at = COALESCE(read_at, ?1) WHERE id = ?2 AND consumed_at IS NULL AND created_at >= ?3`. When 0 rows change, it classifies the failure as Unknown, AlreadyUsed or Expired.
  - Also provides `mark_read` (idempotent), `mark_all_read` (returns the number of changed rows), `unread_count` and `source_of`.
  - `authorize`: `Open` marks the row read without consuming it and ignores unknown ids. `Act` consumes the token and maps to `Mute` or `Update`.
  - All SQL is static strings with binds.
- `sound.rs`:
  - `SoundStrategy` (`toastAudio` / `appPlayback`) and `SoundSettings` (camelCase, `specta::Type`, `#[serde(default)]`); `KNOWN_SOURCES = ["system", "updates"]`.
  - `decide` never returns Custom audio when sound is globally off, the source is off, or a mute is active.
  - Also `apply_mute`, `load`/`save` through `settings::KEY_SOUND`, and `file_uri`, which uses RFC 3986 unreserved characters plus `/` and the drive colon, with uppercase hex.

## Verification

| Check | Result |
|---|---|
| `cargo test -p mornfold-core --test deeplink --test toast_xml` | 6 + 7 passed |
| `cargo test -p mornfold-core --test notifications` | 12 passed (incl. `notifications_source_of`) |
| `cargo test -p mornfold-core` (whole crate) | 33 passed, 0 failed |
| `cargo clippy -p mornfold-core --all-targets -- -D warnings` | clean |
| `cargo fmt -p mornfold-core --check` | clean |
| Snapshot files exist; `toast_basic.snap` contains `activationType="protocol"` and `&amp;for=1h` | yes |
| `grep -n 'format!("<' …/toast_xml.rs` | empty |
| `deeplink.rs` contains `MAX_URL_LEN: usize = 512` and `Ulid::from_string` | yes |
| `store.rs` contains `pub async fn source_of`, `consumed_at IS NULL`, `TOKEN_TTL_MS`, `read_at = COALESCE(read_at` | yes |
| `sound.rs` contains `KNOWN_SOURCES`, `AppPlayback`, `muted_until_ms` | yes |
| `grep -rn 'query!\|AssertSqlSafe\|format!("SELECT\|format!("UPDATE' …/notify` | empty |

## Commits

| Task | Commit | Message |
|---|---|---|
| 1 (RED) | 40720ed | test(01-07): add failing tests for deep-link grammar and toast XML |
| 1 (GREEN) | 447d5ba | feat(01-07): implement mornfold:// deep-link grammar and escaped toast XML |
| 2 (RED) | eefa65c | test(01-07): add failing tests for notification tokens and sound policy |
| 2 (GREEN) | 12b6516 | feat(01-07): add notification store with single-use tokens and sound policy |

## Deviations from Plan

### Additions within plan scope (Rule 2: robustness/security)

1. **Token case canonicalization.** `parse` stores `n` as `Ulid::to_string()` (uppercase). A lowercase link would otherwise pass validation and then never match the stored id. Covered by `deeplink_normalizes_token_case`.
2. **Button labels are sanitized and capped too.** They get the same control-char stripping as title and body, plus a private 40-char cap. The adversarial test also tries a quote-injection label.
3. **Sound settings never block notifications.** `#[serde(default)]` lets partial JSON load, and `load` falls back to the defaults (with a `tracing::warn`) when the JSON is unreadable. Covered by `sound_load_tolerates_partial_and_corrupt_values`.
4. **`apply_mute` keeps a longer existing mute.** It uses the max of the old and new end times. With default settings this still gives exactly `now + 3_600_000`, as the plan's bullet requires.
5. **`file_uri` handles `\\?\` and UNC paths.** Windows resource-path APIs can return these (see the `\\?\` issue with Tauri resource dirs). Without this, the result would be a broken `file://///?/C:/…` URI.
6. **Extra re-exports and helpers.** `notify` re-exports the store and sound types. `MuteDuration::as_ms`/`as_query` and the serde/specta derives on `MuteDuration` are there for the shell and UI.

No Rule 1, 3 or 4 deviations occurred, and no auth gates.

## TDD Gate Compliance

- Task 1: RED commit `40720ed` precedes GREEN commit `447d5ba`. Task 2: RED commit `eefa65c` precedes GREEN commit `12b6516`.
- In both RED states the test crate failed to compile because the `notify` API did not exist yet (unresolved imports). These were not assertion failures.
- No refactor commits were needed.

## Notes for downstream plans

- **01-14 (Windows shell):**
  - Call `toast_xml(&spec)`, then pass the result to `XmlDocument::LoadXml`.
  - Use `ToastSpec.notification_id` as the toast `Tag` if needed. It is not written into the XML.
  - On activation, run `parse` and then `store::authorize`. Then act on `Authorized::{Navigate, Mute, Update}`: for `Mute`, call `sound::apply_mute`, then `sound::save`.
  - Use `store::source_of` to choose the Settings section.
  - Call `store::mark_all_read` when the window is shown, and publish only when it returns more than 0.
- **Strategy B:** when `SoundPlan.app_should_play` is true, the shell must still check `ToastNotifier::Setting()` and the OS notification state before calling `PlaySoundW`.
- **01-09 (specta export):** `SoundSettings.muted_until_ms` is `Option<i64>`, so it needs `BigIntExportBehavior::Number`, like the 01-01 types.

## Known Stubs

None.

## Threat Flags

None. The plan adds no network endpoint, IPC command or file access. The `mornfold://` trust boundary is covered by T-01-07-01/03, and every mitigation in the threat register is implemented and tested:

| Threat | Tests |
|---|---|
| T-01-07-01 | `deeplink_rejects`, `notifications_token_*` |
| T-01-07-02 | `toast_adversarial_title`, `toast_truncates_and_strips_controls` |
| T-01-07-03 | the length and duplicate-key cases in `deeplink_rejects` |
| T-01-07-04 | `notifications_token_single_use` |

## Self-Check: PASSED

All 11 created files and the modified `mod.rs` exist. Commits 40720ed, 447d5ba, eefa65c and 12b6516 are present on the worktree branch.
