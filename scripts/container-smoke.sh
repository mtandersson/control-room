#!/usr/bin/env bash
set -euo pipefail
image=${1:?image required}
# Verify the numeric runtime identity and private data-directory mode on a
# fresh isolated named volume, including a second copy-up of an empty volume.
# Neither permission probe runs the application or has network access.
id=''
volume=''
cleanup() {
  if [[ -n "$id" ]]; then docker stop "$id" >/dev/null 2>&1 || true; fi
  if [[ -n "$volume" ]]; then docker volume rm "$volume" >/dev/null 2>&1 || true; fi
}
trap cleanup EXIT
volume=$(docker volume create)
for _ in 1 2; do
  docker run --rm --network none --mount "type=volume,source=$volume,target=/data" \
    --entrypoint /bin/sh "$image" -ec '
      test "$(id -u)" = 10001
      test "$(id -g)" = 10001
      test "$(stat -c "%u:%g %a" /data)" = "10001:10001 700"
      test -w /data
      test -x /data
      umask 077
      probe=$(mktemp /data/.permission-probe.XXXXXX)
      test "$(stat -c "%a" "$probe")" = 600
      rm -f -- "$probe"
      test -z "$(ls -A /data)"
    '
done
docker volume rm "$volume" >/dev/null
volume=''
id=$(docker run --rm -d -p 127.0.0.1::8080 "$image")
port=$(docker port "$id" 8080/tcp)
for _ in $(seq 1 50); do
  if curl -fsS "http://$port/health/ready" >/dev/null 2>&1; then
    bash "$(dirname "$0")/http-smoke.sh" "http://$port"
    notices=$(curl -fsS "http://$port/third-party-licenses.txt")
    for section in vite svelte esm-env echarts assets axum 'Rust standard library'; do
      grep -q "^===== $section[ :]" <<<"$notices" ||
        { echo "Missing third-party notice: $section" >&2; exit 1; }
    done
    exit 0
  fi
  sleep 0.2
done
docker logs "$id"
exit 1
