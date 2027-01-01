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
bash "$(dirname "$0")/database-container-smoke.sh" "$image"
# Listening on every address takes the owner's word that access is restricted.
id=$(docker run -d --network none "$image")
for _ in $(seq 1 50); do
  [[ $(docker inspect -f '{{.State.Running}}' "$id") == false ]] && break
  sleep 0.1
done
refusal=$(docker logs "$id" 2>&1)
code=$(docker inspect -f '{{.State.Running}} {{.State.ExitCode}}' "$id")
docker rm -f "$id" >/dev/null
id=''
if [[ "$code" != 'false 1' ]] || ! grep -q loopback <<<"$refusal"; then
  echo "Did not refuse to start without CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE ($code): $refusal" >&2
  exit 1
fi
id=$(docker run --rm -d -p 127.0.0.1::8080 -e CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE=1 \
  -e CONTROL_ROOM_OFFLINE=1 "$image")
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
