#!/usr/bin/env bash
# Audit the *actual* Docker build context, with invented sentinels only.
set -euo pipefail
repo=$(git rev-parse --show-toplevel)
commit=${1:-HEAD}
work=$(mktemp -d)
context="$work/context"
tag="control-room-context-test:$(basename "$work" | tr '[:upper:]' '[:lower:]')"
container=''
cleanup() {
  if [[ -n "$container" ]]; then docker rm -f "$container" >/dev/null 2>&1 || true; fi
  docker image rm "$tag" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
mkdir "$context"
git -C "$repo" archive "$commit" | tar -xf - -C "$context"
# Deliberately test inside allowed source directories, not just excluded roots.
sentinels=(.env frontend/.env.local frontend/src/.env.production
  frontend/src/dashboard/assets/local.sqlite3-shm
  frontend/src/dashboard/assets/local.PMTILES
  frontend/src/dashboard/assets/credentials.json
  src/local.db-wal src/local.sqlite src/private.pem src/.npmrc
  src/.aws/credentials frontend/tests/fixture.bin
  .sqlx/local.sqlite .sqlx/.env .sqlx/credentials.json .sqlx/private.pem
  .cargo/credentials.toml .cargo/.env data/local.sqlite root-credential.txt)
for sentinel in "${sentinels[@]}"; do
  mkdir -p "$context/$(dirname "$sentinel")"
  printf '%s\n' 'INVENTED-CONTEXT-TEST-SENTINEL' >"$context/$sentinel"
done
# Scratch image has no network/base download, and no code is executed.
# COPY . exposes exactly the context Docker processed after .dockerignore.
printf 'FROM scratch\nCOPY . /context/\nCMD ["/not-executed"]\n' | \
  docker build --network none -q -f - -t "$tag" "$context" >/dev/null
container=$(docker create "$tag")
docker export "$container" | tar -tf - >"$work/paths"
for expected in Cargo.toml Cargo.lock .cargo/config.toml LICENSE scripts/third-party-notices.sh \
  third-party/pmtiles-LICENSE third-party/murmurhash-js-LICENSE \
  third-party/crc-catalog-LICENSE frontend/package.json frontend/package-lock.json \
  frontend/index.html frontend/tsconfig.json frontend/vite.config.ts \
  frontend/src/dashboard/assets/zones.geojson frontend/src/dashboard/zone-catalog.json frontend/src/dashboard/source-catalog.json src/main.rs; do
  grep -Fxq "context/$expected" "$work/paths" || { echo "Missing required context input: $expected" >&2; exit 1; }
done
# Every generated query description is needed for an offline build.
shopt -s nullglob
queries=("$context"/.sqlx/query-*.json)
if (( ${#queries[@]} == 0 )); then
  echo 'Missing generated SQLite query metadata' >&2; exit 1
fi
for query in "${queries[@]}"; do
  grep -Fxq "context/.sqlx/$(basename "$query")" "$work/paths" || { echo "Missing required SQL metadata: $(basename "$query")" >&2; exit 1; }
done
for sentinel in "${sentinels[@]}"; do
  if grep -Fxq "context/$sentinel" "$work/paths"; then
    echo "Unexpected invented context sentinel: $sentinel" >&2; exit 1
  fi
done
# Nothing outside these compile-time paths should enter the build context.
if ! awk '/^context\// && $0 !~ /^context\/(Dockerfile|LICENSE|Cargo\.(toml|lock)|\.cargo\/?|\.cargo\/config\.toml|\.sqlx\/?|\.sqlx\/query-[0-9a-f]{64}\.json|third-party(\/.*)?|scripts\/?|scripts\/third-party-notices\.sh|frontend\/?|frontend\/(package(-lock)?\.json|index\.html|tsconfig\.json|vite\.config\.ts)|frontend\/src(\/.*)?|src(\/.*)?)?$/ { bad=1 } END { exit bad+0 }' "$work/paths"; then
  echo 'Unexpected path in Docker context' >&2; exit 1
fi
echo 'PASS: required source inputs retained; invented secrets and local artifacts excluded from actual Docker context.'
