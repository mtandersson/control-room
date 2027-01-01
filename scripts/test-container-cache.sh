#!/usr/bin/env bash
# Offline tests: invented identities/tokens and stub CLI only. Never reach GHCR.
set -euo pipefail
scripts=$(cd "$(dirname "$0")" && pwd)
cache_script="$scripts/docker-cache.sh"
gate="$scripts/require-ci-results.sh"
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
sha=1111111111111111111111111111111111111111
other=2222222222222222222222222222222222222222
cache=ghcr.io/mtandersson/control-room-buildcache:main

# Exactly one expected lane succeeds. Test the actual gate used by CI for
# main, pull requests, forks, tags, and every failure/cancel/skip position.
for mode in main pr tag fork; do
  repo=mtandersson/control-room event=push ref=refs/heads/main
  case "$mode" in
    pr) event=pull_request; ref=refs/pull/42/merge;;
    tag) ref=refs/tags/v1.2.3;;
    fork) repo=someone/control-room;;
  esac
  if [[ "$mode" == main ]]; then expected=(success success skipped success); else expected=(success success success skipped); fi
  check_gate() {
    env GITHUB_REPOSITORY="$repo" GITHUB_EVENT_NAME="$event" GITHUB_REF="$ref" bash "$gate" "$@" >/dev/null
  }
  check_gate "${expected[@]}"
  for index in 0 1 2 3; do
    for status in success failure cancelled skipped; do
      [[ "$status" == "${expected[$index]}" ]] && continue
      wrong=("${expected[@]}"); wrong[$index]=$status
      if check_gate "${wrong[@]}"; then echo "Gate accepted wrong $mode result: ${wrong[*]}" >&2; exit 1; fi
    done
  done
done

cat > "$tmp/docker" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
# A token may reach login only; no build/cache export command receives it.
if [[ ${1:-} == login ]]; then
  [[ $# == 5 && "$2" == ghcr.io && "$3" == -u && "$4" == test-actor && "$5" == --password-stdin ]]
  IFS= read -r token
  [[ "$token" == mock-token && -z ${GHCR_TOKEN+x} ]]
  echo login >> "$TRACE"
  [[ ${MOCK_LOGIN_FAIL:-0} == 0 ]]
  exit
fi
[[ -z ${GHCR_TOKEN+x} ]]
printf 'docker %s\n' "$*" >> "$TRACE"
case "$*" in
  'buildx create --driver docker-container --name control-room-buildcache') [[ ${MOCK_SETUP_FAIL:-0} == 0 ]];;
  'buildx inspect control-room-buildcache --bootstrap') ;;
  "buildx imagetools inspect --raw $CACHE") [[ ${MOCK_MISS:-0} == 0 ]];;
  "buildx build --builder control-room-buildcache --progress=plain --label org.opencontainers.image.revision=$SHA --cache-from type=registry,ref=$CACHE --load -t control-room:ci ."|\
  "buildx build --builder control-room-buildcache --progress=plain --label org.opencontainers.image.revision=$SHA --load -t control-room:ci ."|\
  "build --label org.opencontainers.image.revision=$SHA -t control-room:ci .") [[ ${MOCK_BUILD_FAIL:-0} == 0 ]];;
  "buildx build --builder control-room-buildcache --progress=plain --label org.opencontainers.image.revision=$SHA --output type=cacheonly --cache-to type=registry,ref=$CACHE,mode=max,oci-mediatypes=true,image-manifest=true .") [[ ${MOCK_EXPORT_FAIL:-0} == 0 ]];;
  'buildx rm control-room-buildcache'|'logout ghcr.io') ;;
  *) echo "Unexpected Docker command" >&2; exit 99;;
esac
MOCK
cat > "$tmp/git" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
case "$*" in
  'rev-parse HEAD') printf '%s\n' "${MOCK_HEAD:-$SHA}";;
  'ls-remote --exit-code https://github.com/mtandersson/control-room.git refs/heads/main')
    [[ ${MOCK_REMOTE_FAIL:-0} == 0 ]] || exit 1
    printf '%s\trefs/heads/main\n' "${MOCK_REMOTE:-$SHA}";;
  *) exit 99;;
esac
MOCK
cat > "$tmp/curl" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[[ -z ${GHCR_TOKEN+x} ]]
output='' auth=false
while [[ $# -gt 1 ]]; do
  case "$1" in
    --output) output=$2; shift 2;;
    --header) [[ "$2" == @- ]] && auth=true; shift 2;;
    --write-out|--max-time) shift 2;;
    --disable|--silent|--show-error) shift;;
    *) exit 99;;
  esac
done
url=$1
case "$url" in
  'https://ghcr.io/token?service=ghcr.io&scope=repository:mtandersson/control-room-buildcache:pull')
    [[ "$auth" == false && "$output" == /dev/null ]]
    [[ ${MOCK_VISIBILITY_TRANSPORT_FAIL:-0} == 0 ]] || exit 1
    printf '%s' "${MOCK_PUBLIC_STATUS:-403}"
    ;;
  https://api.github.com/users/mtandersson/packages/container/control-room|https://api.github.com/users/mtandersson/packages/container/control-room-buildcache)
    [[ "$auth" == true && "$output" != /dev/null ]]
    IFS= read -r header
    [[ "$header" == 'Authorization: Bearer mock-token' ]]
    [[ ${MOCK_METADATA_TRANSPORT_FAIL:-0} == 0 ]] || exit 1
    if [[ "$url" == */control-room ]]; then
      printf '%s' "${MOCK_RELEASE_STATUS:-200}"
      printf '%s' '{"name":"control-room","owner":{"login":"mtandersson"},"visibility":"public"}' > "$output"
    else
      printf '%s' "${MOCK_PACKAGE_STATUS:-404}"
      printf '{"name":"%s","owner":{"login":"%s"},"visibility":"%s"}' "${MOCK_PACKAGE_NAME:-control-room-buildcache}" "${MOCK_PACKAGE_OWNER:-mtandersson}" "${MOCK_PACKAGE_VISIBILITY:-private}" > "$output"
    fi
    ;;
  *) exit 99;;
esac
MOCK
# jq also processes the returned public metadata, never token material.
real_jq=$(command -v jq)
real_dirname=$(command -v dirname)
cat > "$tmp/jq" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[[ -z ${GHCR_TOKEN+x} ]]
exec "$REAL_JQ" "$@"
MOCK
cat > "$tmp/dirname" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[[ -z ${GHCR_TOKEN+x} ]]
exec "$REAL_DIRNAME" "$@"
MOCK
chmod +x "$tmp/docker" "$tmp/git" "$tmp/curl" "$tmp/jq" "$tmp/dirname"

run() {
  local result=0
  : > "$tmp/trace"; : > "$tmp/output"; : > "$tmp/env"; : > "$tmp/log"
  env -i PATH="$tmp:$PATH" TRACE="$tmp/trace" SHA="$sha" CACHE="$cache" REAL_JQ="$real_jq" REAL_DIRNAME="$real_dirname" \
    RUNNER_TEMP="$tmp" GITHUB_SHA="$sha" GITHUB_REPOSITORY=mtandersson/control-room \
    GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/main GITHUB_ACTOR=test-actor \
    GITHUB_OUTPUT="$tmp/output" GITHUB_ENV="$tmp/env" "$@" > "$tmp/log" 2>&1 || result=$?
  # Refuse even a negative test that accidentally prints a credential or
  # persists its value to workflow outputs. Do not echo the offending bytes.
  if grep -Fq 'mock-token' "$tmp/trace" "$tmp/output" "$tmp/env" "$tmp/log"; then
    echo 'Credential leaked in a mock command or workflow output' >&2; exit 1
  fi
  if [[ -d "$tmp/control-room-docker-cache" ]] && compgen -G "$tmp/control-room-docker-cache/metadata.*" >/dev/null; then
    echo 'Temporary package metadata was not removed' >&2; exit 1
  fi
  cat "$tmp/log"
  return "$result"
}
run bash "$cache_script" setup
[[ -d "$tmp/control-room-docker-cache" ]]
grep -qx 'ready=true' "$tmp/output"
# Setup error is optional and chooses ordinary build.
rm -rf "$tmp/control-room-docker-cache"
run MOCK_SETUP_FAIL=1 bash "$cache_script" setup
grep -qx 'ready=false' "$tmp/output"
run GHCR_TOKEN=mock-token bash "$cache_script" login
grep -qx 'ready=true' "$tmp/output"
run MOCK_LOGIN_FAIL=1 GHCR_TOKEN=mock-token bash "$cache_script" login
grep -qx 'ready=false' "$tmp/output"
# Visibility proof: private existing or absent+nonpublic allowed; public,
# unknown response, unavailable API/registry, and wrong metadata fail closed.
run MOCK_PACKAGE_STATUS=200 GHCR_TOKEN=mock-token bash "$cache_script" login
grep -qx 'ready=true' "$tmp/output"
for failure in MOCK_PUBLIC_STATUS=200 MOCK_PUBLIC_STATUS=401 MOCK_PUBLIC_STATUS=429 MOCK_PUBLIC_STATUS=500 MOCK_VISIBILITY_TRANSPORT_FAIL=1 MOCK_PACKAGE_STATUS=403 MOCK_PACKAGE_STATUS=500 MOCK_METADATA_TRANSPORT_FAIL=1 MOCK_RELEASE_STATUS=404; do
  run "$failure" GHCR_TOKEN=mock-token bash "$cache_script" login
  grep -qx 'ready=false' "$tmp/output"
  [[ ! -s "$tmp/trace" ]]
done
for failure in MOCK_PACKAGE_VISIBILITY=public MOCK_PACKAGE_NAME=wrong MOCK_PACKAGE_OWNER=wrong; do
  run MOCK_PACKAGE_STATUS=200 "$failure" GHCR_TOKEN=mock-token bash "$cache_script" login
  grep -qx 'ready=false' "$tmp/output"
  [[ ! -s "$tmp/trace" ]]
done
run bash "$cache_script" build true true
grep -q -- "--cache-from type=registry,ref=$cache --load" "$tmp/trace"
run MOCK_MISS=1 bash "$cache_script" build true true
if grep -q -- '--cache-from' "$tmp/trace"; then exit 1; fi
run MOCK_PUBLIC_STATUS=200 bash "$cache_script" build true true
if grep -q 'imagetools' "$tmp/trace"; then exit 1; fi
run bash "$cache_script" build true false
if grep -q 'imagetools' "$tmp/trace"; then exit 1; fi
run bash "$cache_script" build false false
grep -q '^docker build --label' "$tmp/trace"
if run MOCK_BUILD_FAIL=1 bash "$cache_script" build true true; then echo 'Build failure was masked' >&2; exit 1; fi
[[ $(grep -c 'buildx build' "$tmp/trace") == 1 ]]
if run MOCK_HEAD="$other" bash "$cache_script" build true true; then exit 1; fi
[[ ! -s "$tmp/trace" ]]
run bash "$cache_script" export
grep -q -- "--output type=cacheonly --cache-to type=registry,ref=$cache,mode=max" "$tmp/trace"
run MOCK_EXPORT_FAIL=1 bash "$cache_script" export
grep -q 'buildx build' "$tmp/trace"
run MOCK_REMOTE="$other" bash "$cache_script" export
[[ ! -s "$tmp/trace" ]]
run MOCK_REMOTE_FAIL=1 bash "$cache_script" export
[[ ! -s "$tmp/trace" ]]
run MOCK_PUBLIC_STATUS=200 bash "$cache_script" export
[[ ! -s "$tmp/trace" ]]
run MOCK_VISIBILITY_TRANSPORT_FAIL=1 bash "$cache_script" export
[[ ! -s "$tmp/trace" ]]
# Direct invocation on PR, fork or tag must fail before any Docker operation.
for event_ref in 'pull_request refs/pull/1/merge' 'push refs/tags/v1.2.3' 'push refs/heads/feature'; do
  read -r event ref <<< "$event_ref"
  if run GITHUB_EVENT_NAME="$event" GITHUB_REF="$ref" GHCR_TOKEN=mock-token bash "$cache_script" login; then exit 1; fi
  [[ ! -s "$tmp/trace" ]]
done
if run GITHUB_REPOSITORY=someone/control-room GHCR_TOKEN=mock-token bash "$cache_script" login; then exit 1; fi
[[ ! -s "$tmp/trace" ]]
run bash "$cache_script" cleanup
[[ ! -e "$tmp/control-room-docker-cache" ]]
echo 'Container lane gate, trust boundary, cache hit/miss, failure, stale export and cleanup tests passed.'
