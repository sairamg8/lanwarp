#!/usr/bin/env bash
set -euo pipefail
repo="repos/$GITHUB_REPOSITORY"
test "$(gh api "$repo/commits/main" --jq .sha)" = "$GITHUB_SHA"
run=$(gh api "$repo/actions/workflows/ci.yml/runs?branch=main&event=push&head_sha=$GITHUB_SHA&per_page=1" \
  --jq '.workflow_runs[0] | select(.conclusion == "success") | .id')
[[ $run =~ ^[0-9]+$ ]]
gh api "$repo/actions/runs/$run/jobs" | jq -e '
  (.jobs | length) >= 3 and all(.jobs[]; .conclusion == "success")' >/dev/null
gh api "$repo/commits/$GITHUB_SHA/status" | jq -e '.total_count == 0 or .state == "success"' >/dev/null
