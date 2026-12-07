#!/usr/bin/env bash
# Wait for the newest GitHub Actions run of a commit to finish, printing each job's
# result, and exit 0 only if the run succeeded.
#
#     scripts/ci-watch.sh [COMMIT]      # default: HEAD
#
# Uses GitHub's public API with curl, so it needs no `gh` login. Unauthenticated
# requests are limited to 60 an hour, so it polls every 90 seconds.
set -euo pipefail

repo=1npo/goldman
sha=$(git rev-parse "${1:-HEAD}")
api="https://api.github.com/repos/$repo/actions/runs"

field() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }

run=""
for _ in $(seq 1 20); do
    run=$(curl -fsS "$api?head_sha=$sha&per_page=1" | field "d['workflow_runs'][0]['id'] if d['workflow_runs'] else ''") || run=""
    [ -n "$run" ] && break
    sleep 15
done
[ -n "$run" ] || { echo "no run found for ${sha:0:7}"; exit 2; }
echo "run $run for ${sha:0:7}: https://github.com/$repo/actions/runs/$run"

while true; do
    status=$(curl -fsS "$api/$run" | field "d['status'] + ' ' + str(d['conclusion'])") || status="unknown"
    case "$status" in completed*) break ;; esac
    sleep 90
done
curl -fsS "$api/$run/jobs" | field "'\n'.join(j['name'] + ': ' + str(j['conclusion']) for j in d['jobs'])"
echo "run $run: $status"
[ "$status" = "completed success" ]
