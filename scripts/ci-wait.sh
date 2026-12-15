#!/usr/bin/env bash
# Windows CI gate (VALIDATION.md "Windows gate").
#
# Pushes the committed HEAD and blocks until the `linux` and `windows`
# check-runs of the CI workflow succeed on it.
#
#   bash scripts/ci-wait.sh
#
# Exit codes:
#   0  both check-runs concluded `success`
#   1  a check-run failed (title, summary and annotations are printed)
#   2  timed out after CI_WAIT_MINUTES (default 75)
#   3  uncommitted changes to tracked files (the gate only tests a commit)
#   4  push rejected (remote branch moved; integrate it first)
#
# Polling uses only the check-runs endpoint. On failure the script prints the
# check-run summary and annotations, then (best effort, skipped silently if
# the proxy refuses `/actions/*`) the failed step names and an error excerpt
# of the job log. It never prints tokens or env vars.
set -euo pipefail

REPO="${CI_WAIT_REPO:-Emsal66/Tempo}"
WAIT_MINUTES="${CI_WAIT_MINUTES:-75}"
POLL_SECONDS="${CI_WAIT_POLL_SECONDS:-60}"
REQUIRED=(linux windows)

log() { printf '[ci-wait] %s\n' "$*"; }

cd "$(git rev-parse --show-toplevel)"

# (1) Only a committed HEAD can be gated.
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  echo "önce commit edin: CI kapısı yalnızca commit edilmiş HEAD'i test eder" >&2
  exit 3
fi

BRANCH="$(git rev-parse --abbrev-ref HEAD)"
if [ "$BRANCH" = "HEAD" ]; then
  echo "detached HEAD: check out a branch before running the CI gate" >&2
  exit 3
fi

# (2) Push, retrying network errors with 2/4/8/16 s backoff.
push_head() {
  local attempt=0 delay out
  for delay in 2 4 8 16 0; do
    attempt=$((attempt + 1))
    if out="$(git push origin HEAD 2>&1)"; then
      printf '%s\n' "$out"
      return 0
    fi
    printf '%s\n' "$out" >&2
    if printf '%s' "$out" | grep -Eqi 'rejected|non-fast-forward|fetch first'; then
      echo "push rejected: origin/$BRANCH has commits that are not in HEAD; integrate them and rerun" >&2
      exit 4
    fi
    if [ "$delay" -eq 0 ]; then
      break
    fi
    log "push attempt $attempt failed; retrying in ${delay}s"
    sleep "$delay"
  done
  echo "git push failed after $attempt attempts" >&2
  return 1
}
push_head

SHA="$(git rev-parse HEAD)"
log "gating $BRANCH @ $SHA (timeout ${WAIT_MINUTES} min)"

# Latest check-run per required name: "<id>\t<status>\t<conclusion>".
# A commit can carry several runs with the same name (push + pull_request,
# re-runs); the highest id is the newest.
latest_runs() {
  gh api "repos/$REPO/commits/$1/check-runs?per_page=100" \
    --jq '.check_runs[] | [.id, .name, .status, (.conclusion // "")] | @tsv'
}

pick() { # pick <runs-tsv> <name>
  printf '%s\n' "$1" | awk -F'\t' -v n="$2" '$2 == n { print $1 "\t" $3 "\t" $4 }' |
    sort -n -k1,1 | tail -n 1
}

report_failure() { # report_failure <id> <name> <conclusion>
  local id="$1" name="$2" conclusion="$3"
  echo "==== check-run '$name' concluded: $conclusion (id $id) ====" >&2
  gh api "repos/$REPO/check-runs/$id" \
    --jq '"title:   " + (.output.title // "-") + "\nsummary: " + (.output.summary // "-")' >&2 || true
  echo "---- annotations ----" >&2
  gh api "repos/$REPO/check-runs/$id/annotations?per_page=100" \
    --jq '.[] | "\(.path):\(.start_line) [\(.annotation_level)] \(.title // "")\n  \(.message)"' >&2 || true
  # Best effort: an Actions check-run id is also its job id. The annotation
  # alone is usually just "Process completed with exit code 1", so print the
  # failed step names and an error excerpt of the job log when the endpoints
  # are reachable (CI holds no secrets, and GitHub masks registered ones).
  local steps logtxt
  if steps="$(gh api "repos/$REPO/actions/jobs/$id" \
    --jq '.steps[] | select(.conclusion == "failure") | "failed step: \(.name)"' 2>/dev/null)"; then
    if [ -n "$steps" ]; then
      printf '%s\n' "$steps" >&2
    fi
    if logtxt="$(gh api "repos/$REPO/actions/jobs/$id/logs" 2>/dev/null)"; then
      echo "---- job log excerpt (errors) ----" >&2
      printf '%s\n' "$logtxt" |
        sed -E 's/^[0-9]{4}-[0-9T:.-]+Z //; s/\x1b\[[0-9;]*m//g' |
        grep -E -B 8 -A 4 'error(\[E[0-9]+\])?:|##\[error\]|panicked|FAILED|STATUS_' |
        tail -n 80 >&2 || true
    fi
  fi
}

deadline=$(($(date +%s) + WAIT_MINUTES * 60))

while :; do
  runs="$(latest_runs "$SHA" 2>/dev/null || true)"
  all_done=1
  any_failed=0
  any_cancelled=0
  states=()
  for name in "${REQUIRED[@]}"; do
    row="$(pick "$runs" "$name")"
    if [ -z "$row" ]; then
      states+=("$name=pending")
      all_done=0
      continue
    fi
    IFS=$'\t' read -r id status conclusion <<<"$row"
    states+=("$name=$status${conclusion:+/$conclusion}")
    if [ "$status" != "completed" ]; then
      all_done=0
    elif [ "$conclusion" = "cancelled" ]; then
      any_cancelled=1
    elif [ "$conclusion" != "success" ]; then
      any_failed=1
    fi
  done
  log "$(date -u +%H:%M:%S) ${SHA:0:12} ${states[*]}"

  # (4) A cancelled run usually means a newer push to the same branch
  # superseded this one (concurrency: cancel-in-progress). Follow the newer
  # head when it contains this commit.
  if [ "$any_cancelled" -eq 1 ]; then
    git fetch --quiet origin "$BRANCH" || true
    remote_head="$(git rev-parse --verify --quiet FETCH_HEAD || true)"
    if [ -n "$remote_head" ] && [ "$remote_head" != "$SHA" ] &&
      git merge-base --is-ancestor "$SHA" "$remote_head"; then
      log "run on ${SHA:0:12} was cancelled by a newer push; following ${remote_head:0:12}"
      SHA="$remote_head"
      continue
    fi
    if [ "$all_done" -eq 1 ]; then
      for name in "${REQUIRED[@]}"; do
        IFS=$'\t' read -r id status conclusion <<<"$(pick "$runs" "$name")"
        if [ "$conclusion" != "success" ]; then
          report_failure "$id" "$name" "$conclusion"
        fi
      done
      echo "CI was cancelled on $SHA and no newer descendant head exists on origin/$BRANCH" >&2
      exit 1
    fi
  fi

  # (5) Verdict once both required runs have completed.
  if [ "$all_done" -eq 1 ]; then
    if [ "$any_failed" -eq 0 ] && [ "$any_cancelled" -eq 0 ]; then
      log "linux and windows succeeded on $SHA"
      exit 0
    fi
    for name in "${REQUIRED[@]}"; do
      IFS=$'\t' read -r id status conclusion <<<"$(pick "$runs" "$name")"
      if [ "$conclusion" != "success" ]; then
        report_failure "$id" "$name" "$conclusion"
      fi
    done
    exit 1
  fi

  if [ "$(date +%s)" -ge "$deadline" ]; then
    echo "timed out after ${WAIT_MINUTES} min waiting for CI on $SHA (${states[*]})" >&2
    exit 2
  fi
  sleep "$POLL_SECONDS"
done
