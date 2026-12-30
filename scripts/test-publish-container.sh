#!/usr/bin/env bash
# Offline publication regression tests: the real publisher is executed with
# test-only environment values and stubbed CLI commands, never a live registry.
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/publish-container.sh"
bash_bin=$(command -v bash)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
sha=1111111111111111111111111111111111111111
newer=2222222222222222222222222222222222222222
image=ghcr.io/mtandersson/control-room

cat > "$tmp/docker" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
case "${1:-}" in
  image)
    [[ $# == 5 && "$2" == inspect && "$3" == --format &&
      "$4" == '{{ index .Config.Labels "org.opencontainers.image.revision" }}' &&
      "$5" == control-room:ci ]]
    echo inspect >> "$TRACE"
    [[ "${MOCK_INSPECT_FAIL:-0}" == 0 ]] || exit 23
    printf '%s\n' "$MOCK_IMAGE_SHA"
    ;;
  login)
    [[ $# == 5 && "$2" == ghcr.io && "$3" == -u && "$4" == test-actor &&
      "$5" == --password-stdin ]]
    IFS= read -r token
    [[ "$token" == mock-token ]]
    echo login >> "$TRACE"
    ;;
  tag)
    [[ $# == 3 && "$2" == control-room:ci &&
      "$3" == ghcr.io/mtandersson/control-room:* ]]
    echo "tag:$3" >> "$TRACE"
    ;;
  push)
    [[ $# == 2 && "$2" == ghcr.io/mtandersson/control-room:* ]]
    echo "push:$2" >> "$TRACE"
    [[ "${MOCK_PUSH_FAIL:-0}" == 0 ]] || exit 24
    ;;
  *) exit 99 ;;
esac
MOCK

cat > "$tmp/gh" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[[ $# == 4 && "$1" == api &&
  "$2" == repos/mtandersson/control-room/git/ref/heads/main &&
  "$3" == --jq && "$4" == .object.sha ]]
echo main-head >> "$TRACE"
[[ "${MOCK_API_FAIL:-0}" == 0 ]] || exit 25
printf '%s\n' "$MOCK_MAIN_SHA"
MOCK
chmod +x "$tmp/docker" "$tmp/gh"

run_case() {
  local name=$1 expected=$2 expected_trace=$3 status=0 actual
  shift 3
  : > "$tmp/trace"
  # Limit PATH to the mock commands and Bash itself. Do not pass an actual
  # GitHub token, Docker configuration, credentials or other runner env.
  env -i PATH="$tmp:$(dirname "$bash_bin")" \
    TRACE="$tmp/trace" \
    GITHUB_REPOSITORY=mtandersson/control-room GITHUB_EVENT_NAME=push \
    GITHUB_REF=refs/heads/main GITHUB_SHA="$sha" GITHUB_ACTOR=test-actor \
    GH_TOKEN=mock-token MOCK_IMAGE_SHA="$sha" MOCK_MAIN_SHA="$sha" \
    "$@" "$bash_bin" "$script" > "$tmp/output" 2>&1 || status=$?
  actual=$(cat "$tmp/trace")
  if [[ "$expected" == success && "$status" != 0 ||
        "$expected" == failure && "$status" == 0 ||
        "$actual" != "$expected_trace" ]]; then
    printf 'FAIL: %s (status %s)\nExpected trace:\n%s\nActual trace:\n%s\n' \
      "$name" "$status" "$expected_trace" "$actual" >&2
    cat "$tmp/output" >&2
    exit 1
  fi
  printf 'PASS: %s\n' "$name"
}

main_prefix=$(printf 'inspect\nlogin\ntag:%s:latest\nmain-head' "$image")
main_trace=$(printf '%s\npush:%s:latest' "$main_prefix" "$image")
release_trace=$(printf 'inspect\nlogin\ntag:%s:sha-%s\npush:%s:sha-%s\ntag:%s:v1.2.3\npush:%s:v1.2.3' \
  "$image" "$sha" "$image" "$sha" "$image" "$image")

run_case 'current main publishes only latest after fresh head check' success "$main_trace"
run_case 'newer main publishes its tested image first' success "$main_trace" GITHUB_SHA="$newer" MOCK_IMAGE_SHA="$newer" MOCK_MAIN_SHA="$newer"
run_case 'older main finishing later cannot overwrite latest' success "$main_prefix" MOCK_MAIN_SHA="$newer"
run_case 'head API failure fails closed without a push' failure "$main_prefix" MOCK_API_FAIL=1
run_case 'malformed head SHA fails closed' failure "$main_prefix" MOCK_MAIN_SHA=unknown
run_case 'failed push propagates failure' failure "$main_trace" MOCK_PUSH_FAIL=1
run_case 'older stable release never modifies newer main latest' success "$release_trace" GITHUB_REF=refs/tags/v1.2.3 MOCK_MAIN_SHA="$newer"
run_case 'wrong tested image revision prevents authentication' failure inspect MOCK_IMAGE_SHA="$newer"
run_case 'missing revision label prevents authentication' failure inspect MOCK_IMAGE_SHA=
run_case 'image inspect failure prevents authentication' failure inspect MOCK_INSPECT_FAIL=1
run_case 'invalid CI SHA prevents image access' failure '' GITHUB_SHA=invalid

for ref in refs/tags/v1.2 refs/tags/v1.2.3-rc1 refs/tags/v01.2.3 refs/heads/feature refs/pull/42/merge; do
  run_case "invalid publication ref $ref" success '' GITHUB_REF="$ref"
done
run_case 'pull request cannot publish even if ref appears to be main' success '' GITHUB_EVENT_NAME=pull_request
run_case 'fork cannot publish upstream package' success '' GITHUB_REPOSITORY=other/control-room
