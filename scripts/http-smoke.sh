#!/usr/bin/env bash
set -euo pipefail
url=${1:?base URL required}
curl -fsS "$url/health/live" | grep -q '"status":"ok"'
curl -fsS "$url/health/ready" | grep -q '"mode":"demo"'
curl -fsS "$url/api/v1/snapshot" | grep -q '"mode":"demo"'
page=$(curl -fsS "$url/")
grep -q '<title>Control Room</title>' <<<"$page"
asset=$(grep -oE '/assets/[^"]+\.js' <<<"$page" | head -n1)
test -n "$asset"
curl -fsS "$url$asset" >/dev/null
