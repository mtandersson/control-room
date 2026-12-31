#!/usr/bin/env bash
set -euo pipefail

binary=${1:-target/debug/control-room}
binary=$(realpath "$binary")
log=$(mktemp)
# An empty working directory, so a developer's .env does not affect the test.
work=$(mktemp -d)
(cd "$work" && CONTROL_ROOM_BIND=127.0.0.1:0 CONTROL_ROOM_OFFLINE=1 exec "$binary") >"$log" 2>&1 &
pid=$!
cleanup() { kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; rm -rf "$log" "$work"; }
trap cleanup EXIT
for _ in $(seq 1 50); do
  address=$(sed -n 's/^Control Room: http:\/\///p' "$log")
  if [ -n "$address" ] && curl -fsS "http://$address/health/ready" >/dev/null; then
    bash "$(dirname "$0")/http-smoke.sh" "http://$address"
    exit 0
  fi
  sleep 0.1
done
cat "$log"
exit 1
