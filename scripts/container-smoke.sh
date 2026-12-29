#!/usr/bin/env bash
set -euo pipefail
image=${1:?image required}
id=$(docker run --rm -d -p 127.0.0.1::8080 "$image")
trap 'docker stop "$id" >/dev/null 2>&1 || true' EXIT
port=$(docker port "$id" 8080/tcp)
for _ in $(seq 1 50); do
  if curl -fsS "http://$port/health/ready" >/dev/null 2>&1; then
    bash "$(dirname "$0")/http-smoke.sh" "http://$port"
    exit 0
  fi
  sleep 0.2
done
docker logs "$id"
exit 1
