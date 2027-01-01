#!/usr/bin/env bash
# Public registry cache: anonymous CI readers, trusted-main-only writers. The application is still built, loaded,
# smoke-tested and saved by the caller; this cache is never a release image.
set -euo pipefail
# Keep the token in this shell only, from before the first external command.
# Both metadata authentication and Docker login use stdin, never child env.
export -n GHCR_TOKEN
source "$(dirname "$0")/ci-trust.sh"
mode=${1:-}
# Disallow even a mistakenly injected credential in the anonymous reader lane.
if ! public_cache_ci || { ! trusted_main && [[ ${GHCR_TOKEN+x} ]]; }; then
  echo 'Registry caching is restricted to public CI with anonymous readers.' >&2
  exit 1
fi
if [[ "$mode" == login || "$mode" == export ]] && ! trusted_main; then
  echo 'Registry authentication and export are restricted to trusted main pushes.' >&2
  exit 1
fi

cache=ghcr.io/mtandersson/control-room-buildcache:main
builder=control-room-buildcache
config=${RUNNER_TEMP:?runner temp required}/control-room-docker-cache
context=$RUNNER_TEMP/control-room-public-cache-context
sha=${GITHUB_SHA:?commit SHA required}
[[ "$sha" =~ ^[0-9a-f]{40}$ ]] || { echo 'Invalid revision' >&2; exit 1; }
export DOCKER_CONFIG="$config"

# Require the deliberately public existing cache. Discard the anonymous token
# response; no credential is retained or logged. A miss or ambiguous response
# disables shared caching without affecting the ordinary build.
cache_public() {
  local status
  status=$(curl --disable --silent --show-error --max-time 10 --output /dev/null --write-out '%{http_code}' \
    'https://ghcr.io/token?service=ghcr.io&scope=repository:mtandersson/control-room-buildcache:pull') || return 1
  [[ "$status" == 200 ]]
}

# Only the trusted writer additionally verifies authenticated metadata for the
# exact existing package and owner. No first-time creation or visibility change.
public_cache_verified() {
  cache_public || return 1
  local temp status
  temp=$(mktemp "$config/metadata.XXXXXXXX") || return 1
  if ! status=$(printf 'Authorization: Bearer %s\n' "$GHCR_TOKEN" | curl --disable --silent --show-error --max-time 10 \
    --header @- --header 'Accept: application/vnd.github+json' --output "$temp" --write-out '%{http_code}' \
    'https://api.github.com/users/mtandersson/packages/container/control-room-buildcache'); then
    rm -f "$temp"; return 1
  fi
  if [[ "$status" != 200 ]] || ! jq -e '.name == "control-room-buildcache" and .owner.login == "mtandersson" and .repository.full_name == "mtandersson/control-room" and .visibility == "public"' "$temp" >/dev/null 2>&1; then
    rm -f "$temp"; return 1
  fi
  rm -f "$temp"
}

# Exact tracked commit only, never the CI checkout with untracked artifacts,
# credentials, local databases or .git. Pin and test the public build policy
# before any cache import/export; build arguments/secrets are never passed.
prepare_context() {
  [[ $(git rev-parse HEAD) == "$sha" ]] || return 1
  mkdir -m 700 "$context" || return 1
  git archive --format=tar "$sha" | tar -xf - -C "$context" || return 1
  python3 "$context/scripts/check-public-cache-context.py" "$context"
}

# All arguments shared by the tested build and the optional hot export. The
# builder gets registry auth through Docker, never a secret/build arg/context.
build_args=(--builder "$builder" --progress=plain --label "org.opencontainers.image.revision=$sha")
case "$mode" in
  setup)
    if ! cache_public || ! prepare_context; then
      echo '::notice::Public registry cache or reviewed public context unavailable; using ordinary build.'
      echo 'ready=false' >> "${GITHUB_OUTPUT:?}"
      exit 0
    fi
    mkdir -m 700 "$config"
    # Isolated Docker config: empty for every anonymous reader, login only on main.
    printf 'DOCKER_CONFIG=%s\n' "$config" >> "${GITHUB_ENV:?}"
    if docker buildx create --driver docker-container --name "$builder" && docker buildx inspect "$builder" --bootstrap; then
      echo 'ready=true' >> "${GITHUB_OUTPUT:?}"
    else
      echo '::warning::Registry-cache builder unavailable; using the ordinary Docker build.'
      echo 'ready=false' >> "${GITHUB_OUTPUT:?}"
    fi
    ;;
  login)
    if ! public_cache_verified; then
      echo '::warning::Cannot verify the existing public registry cache; shared cache disabled.'
      echo 'ready=false' >> "${GITHUB_OUTPUT:?}"
      exit 0
    fi
    if printf '%s\n' "${GHCR_TOKEN:?workflow token required}" | docker login ghcr.io -u "${GITHUB_ACTOR:?}" --password-stdin; then
      echo 'ready=true' >> "${GITHUB_OUTPUT:?}"
    else
      echo '::warning::Registry-cache login failed; building without shared cache.'
      echo 'ready=false' >> "${GITHUB_OUTPUT:?}"
    fi
    ;;
  build)
    [[ $(git rev-parse HEAD) == "$sha" ]]
    if [[ ${2:-} != true ]]; then
      # Do not retry a failing source build; only builder setup can select this
      # fallback. The ordinary driver was never replaced (no buildx --use).
      docker build --label "org.opencontainers.image.revision=$sha" -t control-room:ci .
      exit
    fi
    imports=()
    if [[ ${3:-} == true ]]; then
      # Newly created, missing, or temporarily unavailable cache is a cold
      # build, not a reason to block publication. Never retry a failed build.
      if cache_public && docker buildx imagetools inspect --raw "$cache" >/dev/null 2>&1; then
        imports=(--cache-from "type=registry,ref=$cache")
      else
        echo '::notice::Registry cache absent or unavailable; building cold.'
      fi
    fi
    [[ -d "$context" && ! -L "$context" ]]
    docker buildx build "${build_args[@]}" "${imports[@]}" --load -t control-room:ci "$context"
    ;;
  export)
    [[ $(git rev-parse HEAD) == "$sha" ]]
    # Caller serializes cache writers. A superseded main run may still finish
    # its tested artifact, but must not overwrite the latest reusable cache.
    if ! head=$(git ls-remote --exit-code https://github.com/mtandersson/control-room.git refs/heads/main); then
      echo '::warning::Could not confirm main; skipping optional registry cache export.'
      exit 0
    fi
    if [[ "$head" != "$sha"$'\t'refs/heads/main ]]; then
      echo '::notice::Skipping superseded main registry cache export.'
      exit 0
    fi
    # Recheck the existing public package immediately before the write; never
    # initialize an absent package or make a private package public.
    if ! cache_public; then
      echo '::warning::Registry cache is no longer verified public; skipping export.'
      exit 0
    fi
    [[ -d "$context" && ! -L "$context" ]]
    # Same builder with a hot graph; do not load, push or replace the tested
    # release image. Bound the optional export so it cannot stall CI indefinitely.
    if ! timeout --kill-after=10s 120s docker buildx build "${build_args[@]}" \
        --output type=cacheonly --cache-to "type=registry,ref=$cache,mode=max,oci-mediatypes=true,image-manifest=true" "$context"; then
      echo '::warning::Optional registry cache export failed or timed out; tested container remains valid.'
    fi
    ;;
  cleanup)
    docker buildx rm "$builder" >/dev/null 2>&1 || true
    if trusted_main; then docker logout ghcr.io >/dev/null 2>&1 || true; fi
    rm -rf -- "$config" "$context"
    ;;
  *) echo "Unknown registry cache operation: ${1:-}" >&2; exit 2 ;;
esac
