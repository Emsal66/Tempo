---
phase: 01-windows-kabu-u-ve-platform-altyap-s
plan: 10
subsystem: infra
tags: [ci, github-actions, windows-2025, nsis, cargo-xwin, gate]

# Dependency graph
requires:
  - phase: 01-windows-kabu-u-ve-platform-altyap-s (01-05..01-09)
    provides: workspace crates, shell crate mornfold-app, bindings test, ui build, tauri.conf.json (NSIS, createUpdaterArtifacts false)
provides:
  - ".github/workflows/ci.yml: `linux` job (full suite + xwin) and `windows` job (tests, NSIS, startup smoke, artifact)"
  - "scripts/ci-wait.sh: push + check-runs polling gate used by later plans (exit 0/1/2/3/4)"
affects: [01-12, 01-13, 01-14, 01-15, 01-16, 01-17, 01-18, 01-19]

# Tech tracking
tech-stack:
  added: [actions/checkout v5.1.0, pnpm/action-setup v4.4.0, actions/setup-node v7.2.0, Swatinem/rust-cache v2.9.3, actions/upload-artifact v4.6.2]
  patterns:
    - "Third-party actions pinned by 40-char commit SHA (resolved with git ls-remote, peeled ^{} line for annotated tags)"
    - "CI gate polls check-runs; on failure it prints annotations plus failed step names and a job-log error excerpt"

key-files:
  created:
    - .github/workflows/ci.yml
    - scripts/ci-wait.sh
  modified: []

key-decisions:
  - "on.push uses branches ['**'] + tags-ignore ['v*'], which covers ccr-e73457d9-wk20wi and main; pull_request only (no privileged PR trigger)"
  - "Linux job also installs clang, lld and llvm so cargo xwin has clang-cl, lld-link and llvm-lib for ring/aws-lc-sys/libsqlite3-sys"
  - "Startup smoke matches the startup log line with \\u escapes (ba\\u015flat\\u0131ld\\u0131), so the check does not depend on the pwsh script file encoding"
  - "ci-wait.sh follows a newer descendant remote head when a run is cancelled by the concurrency group (verified live: dcb8025 -> 871a509)"

patterns-established:
  - "Windows gate: commit, then `bash scripts/ci-wait.sh`; exit 3 = dirty tree, 4 = push rejected"

requirements-completed: []  # SHELL-01 not complete: the Windows job is red (blocker below), so no NSIS artifact yet

# Metrics
duration: 28min
completed: 2026-12-15
---

# Phase 1 Plan 10: CI Workflow and Windows Gate Summary

**The CI workflow and the ci-wait gate are in place. The `linux` job is green, but the `windows` job fails in `cargo test --workspace`: the `tests/bindings.rs` binary exits with STATUS_ENTRYPOINT_NOT_FOUND because `src-tauri/build.rs` (plan 01-09) does not embed the Common Controls v6 manifest into test binaries.**

## Performance

- **Duration:** about 28 min
- **Started:** 2026-12-15T10:55Z
- **Completed:** 2026-12-15T11:23Z
- **Tasks:** 1 of 2 complete. Task 2 (drive CI to green) is blocked by product code.
- **Files modified:** 2

## Accomplishments

- `.github/workflows/ci.yml` (`CI`):
  - `linux` on ubuntu-24.04: fmt, clippy `-D warnings`, `cargo test --workspace`, a bindings drift check (`git diff --exit-code ui/src/bindings.ts`), cargo-xwin 0.23.1 (installed only if not already cached), `cargo xwin check --target x86_64-pc-windows-msvc -p mornfold-app`, Biome, tsc and Vitest.
  - `windows` on windows-2025: `cargo test --workspace`, `pnpm tauri build --bundles nsis`, a `--minimized` startup smoke (`HasExited` check plus the log tail), and upload of the `mornfold-nsis-${{ github.sha }}` artifact (14-day retention).
  - Security: `permissions: contents: read`, no `secrets.` references, and SHA-pinned actions.
- `scripts/ci-wait.sh`:
  - Refuses a dirty tree and pushes with backoff.
  - Polls check-runs for the newest `linux` and `windows` runs.
  - Follows a superseding descendant head when a run is cancelled.
  - On failure, prints annotations, the failed step names and a job-log error excerpt.
- Verified live:
  - The cancelled-run follow path worked (an orchestrator push superseded the first run).
  - The `linux` job is green on 871a509 (about 9 min cold) and on 3c4e2ad (about 3.5 min warm).

## Task Commits

1. **Task 1: ci.yml + ci-wait.sh**: `dcb8025` (ci)
2. **Task 2 fix iteration 1: ci-wait failure diagnostics**: `3c4e2ad` (fix)

## CI Runs

| HEAD | linux | windows | Notes |
|------|-------|---------|-------|
| dcb8025 | cancelled | cancelled | Superseded by the orchestrator push 871a509. ci-wait followed it automatically. |
| 871a509 | success (check-run 152473837052) | failure (152473837865) | `cargo test` step: bindings test STATUS_ENTRYPOINT_NOT_FOUND |
| 3c4e2ad | success | failure (152480960087) | Same failure, so it is deterministic and not a flake |

**NSIS artifact:** none yet. The `Build NSIS installer`, `Startup smoke` and `Upload NSIS installer` steps were skipped because `cargo test` failed first. Once the blocker is fixed, the artifact for the green HEAD will be named `mornfold-nsis-<sha>`.

## BLOCKER (owner: plan 01-09, `src-tauri/build.rs`)

Failing step: `windows` → `cargo test (includes cfg(windows) tests)`. Exact output:

```
     Running tests\bindings.rs (target\debug\deps\bindings-1ea04ea2958edd9e.exe)
error: test failed, to rerun pass `-p mornfold-app --test bindings`
Caused by:
  process didn't exit successfully: `D:\a\Tempo\Tempo\target\debug\deps\bindings-1ea04ea2958edd9e.exe` (exit code: 0xc0000139, STATUS_ENTRYPOINT_NOT_FOUND)
```

The annotation only says `.github:844 [failure] Process completed with exit code 1.`

**Cause:**
- `tauri_build::build()` embeds the app manifest, which declares the Microsoft.Windows.Common-Controls 6.0.0.0 dependency, only into the **bin** target, via a resource linked into bins.
- Integration-test executables that link tauri (here `tests/bindings.rs`) load comctl32 v5. Its import of a v6-only entry point (e.g. `TaskDialogIndirect`) then fails at process load.
- The lib unit tests (`window::tests::toggle_rule`) still pass.
- Tauri's own `examples/api/src-tauri/build.rs` works around this the same way.

**Suggested fix (product code, so not applied here):**
- In `src-tauri/build.rs`, for `CARGO_CFG_TARGET_OS == "windows"` and `CARGO_CFG_TARGET_ENV == "msvc"`, embed the manifest for test targets. Pick one variant:
  - **Narrow:**
    ```
    cargo:rustc-link-arg-tests=/MANIFEST:EMBED
    cargo:rustc-link-arg-tests=/MANIFESTINPUT:<CARGO_MANIFEST_DIR>/windows-app-manifest.xml
    ```
    plus `cargo:rerun-if-changed` for the manifest file.
  - **Tauri example:** call `tauri_build::try_build(Attributes::new().windows_attributes(WindowsAttributes::new_without_app_manifest()))` and emit `cargo:rustc-link-arg=/MANIFEST:EMBED` plus `/MANIFESTINPUT:` for all targets. This also covers lib unit-test binaries, which matters once 01-12/01-14 add cfg(windows) tests that pull in more of tauri.
- The manifest file is a copy of tauri-build 2.7.6 `src/windows-app-manifest.xml`: a single `<dependency>` on `Microsoft.Windows.Common-Controls` version `6.0.0.0`, `processorArchitecture="*"`, `language="*"`, and the standard Common-Controls publicKeyToken.
- Verify with `bash scripts/ci-wait.sh`. `cargo xwin check` does not link, so it cannot catch this.

## Files Created/Modified

- `.github/workflows/ci.yml`: the CI workflow (linux and windows jobs)
- `scripts/ci-wait.sh`: the Windows gate (push + check-runs polling + failure diagnostics)

## Decisions Made

See `key-decisions` in the frontmatter. Action versions:
- checkout v5.1.0: the plan allowed v4 or v5, and v5 runs on node24.
- pnpm/action-setup v4.4.0: the v4 major the plan named. Its commit is also the v5.0.0 commit and runs on node24.
- setup-node v7.2.0: the latest major, as the plan said.
- rust-cache v2.9.3.
- upload-artifact v4.6.2: the v4 major the plan named. It runs on node20, which GitHub runs on node24. If it is ever refused, move to v7.0.2 (`cf430e030ddbb5b0abf93d22962f4752f3646cd9`).

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 3 - Blocking] clang/lld/llvm added to the linux apt step**
- **Found during:** Task 1
- **Issue:** `cargo xwin check` compiles C dependencies (ring, aws-lc-sys, libsqlite3-sys) with clang-cl, llvm-lib and lld-link. The plan's apt list has only the Tauri deps.
- **Fix:** Added `clang lld llvm` to the apt install. The linux job is green, including the xwin step.
- **Commit:** dcb8025

**2. [Rule 2 - Missing diagnostics] ci-wait prints failed step names and a job-log error excerpt**
- **Found during:** Task 2, iteration 1
- **Issue:** The check-run output is empty and the only annotation is "Process completed with exit code 1", so a failing gate was undiagnosable. Contrary to the plan's note, `gh api repos/Emsal66/Tempo/actions/jobs/<id>` and `/logs` **are** reachable from this container.
- **Fix:** `report_failure` now also prints the failed step names and up to 80 log lines around error markers. This is best effort and silent if refused. Timestamps and ANSI codes are stripped. CI holds no secrets, and GitHub masks registered ones. This widens T-01-10-06 from "summaries and annotations" to "plus error log excerpts of a secret-free job".
- **Commit:** 3c4e2ad

**3. Grep-gate wording:** Comments in ci.yml originally named the forbidden trigger and runner alias, which tripped the `! grep` gates. They were reworded before the Task 1 commit.

## Issues Encountered

- The Windows job blocker is described above. The fix iteration budget was not spent on it because the fix lives in product code (`src-tauri/build.rs`, plan 01-09), which this plan may not edit.

## Next Phase Readiness

- Every later plan can use `bash scripts/ci-wait.sh` now. It will stay red on `windows` until the build.rs manifest fix lands.
- Still unverified until then: the NSIS build on windows-2025, the startup smoke (including whether WebView2 starts on a non-interactive runner, see plan Task 2 fallback) and the artifact upload.

## Self-Check: PASSED

- FOUND: .github/workflows/ci.yml
- FOUND: scripts/ci-wait.sh
- FOUND: dcb8025, 3c4e2ad (both pushed to origin/ccr-e73457d9-wk20wi)
- Task 1 grep gates and acceptance greps: all pass. `bash scripts/ci-wait.sh`: exit 1 (windows failure, blocker above).
