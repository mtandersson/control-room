#!/usr/bin/env bash
# Trusted-main only registry cache. The application is still built, loaded,
# smoke-tested and saved by the caller; this cache is never a release image.
set -euo pipefail
# Keep the token in this shell only, from before the first external command.
# Both metadata authentication and Docker login use stdin, never child env.
export -n GHCR_TOKEN
source "$(dirname "$0")/ci-trust.sh"
if ! trusted_main; then
  echo 'Registry caching is restricted to this repository main pushes.' >&2
  exit 1
fi

cache=ghcr.io/mtandersson/control-room-buildcache:main
builder=control-room-buildcache
config=${RUNNER_TEMP:?runner temp required}/control-room-docker-cache
sha=${GITHUB_SHA:?commit SHA required}
[[ "$sha" =~ ^[0-9a-f]{40}$ ]] || { echo 'Invalid revision' >&2; exit 1; }
export DOCKER_CONFIG="$config"

# GHCR grants anonymous pull tokens for public packages. A private or absent
# package returns 403; anything else (including transport errors) is ambiguous.
# Discard the response so no registry token is ever retained or logged.
cache_not_public() {
  local status
  status=$(curl --disable --silent --show-error --max-time 10 --output /dev/null --write-out '%{http_code}' \
    'https://ghcr.io/token?service=ghcr.io&scope=repository:mtandersson/control-room-buildcache:pull') || return 1
  [[ "$status" == 403 ]]
}

# Probe authenticated metadata using the same short-lived workflow token as
# login. 404 may mean a missing package (GHCR creates it private by default)
# or a private package inaccessible to this token; a public name is separately
# ruled out by the anonymous registry check. Other statuses fail closed.
# Validate the known public release package first, proving the metadata endpoint
# and credentials work; never write a registry package's visibility settings.
private_cache_or_absent() {
  cache_not_public || return 1
  local temp status pkg
  temp=$(mktemp "$config/metadata.XXXXXXXX") || return 1
  for pkg in control-room control-room-buildcache; do
    if ! status=$(printf 'Authorization: Bearer %s\n' "$GHCR_TOKEN" | curl --disable --silent --show-error --max-time 10 \
      --header @- --header 'Accept: application/vnd.github+json' --output "$temp" --write-out '%{http_code}' \
      "https://api.github.com/users/mtandersson/packages/container/$pkg"); then
      rm -f "$temp"; return 1
    fi
    if [[ "$pkg" == control-room ]]; then
      if [[ "$status" != 200 ]] || ! jq -e '.name == "control-room" and .owner.login == "mtandersson"' "$temp" >/dev/null 2>&1; then
        rm -f "$temp"; return 1
      fi
    elif [[ "$status" == 200 ]]; then
      if ! jq -e '.name == "control-room-buildcache" and .owner.login == "mtandersson" and .visibility == "private"' "$temp" >/dev/null 2>&1; then
        rm -f "$temp"; return 1
      fi
    elif [[ "$status" != 404 ]]; then
      rm -f "$temp"; return 1
    fi
  done
  rm -f "$temp"
}

# All arguments shared by the tested build and the optional hot export. The
# builder gets registry auth through Docker, never a secret/build arg/context.
build_args=(--builder "$builder" --progress=plain --label "org.opencontainers.image.revision=$sha")
case ${1:-} in
  setup)
    mkdir -m 700 "$config"
    # Persist the private config path only for this trusted, ephemeral job.
    printf 'DOCKER_CONFIG=%s\n' "$config" >> "${GITHUB_ENV:?}"
    if docker buildx create --driver docker-container --name "$builder" && docker buildx inspect "$builder" --bootstrap; then
      echo 'ready=true' >> "${GITHUB_OUTPUT:?}"
    else
      echo '::warning::Registry-cache builder unavailable; using the ordinary Docker build.'
      echo 'ready=false' >> "${GITHUB_OUTPUT:?}"
    fi
    ;;
  login)
    if ! private_cache_or_absent; then
      echo '::warning::Cannot establish that registry cache is private or absent; shared cache disabled.'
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
      if cache_not_public && docker buildx imagetools inspect --raw "$cache" >/dev/null 2>&1; then
        imports=(--cache-from "type=registry,ref=$cache")
      else
        echo '::notice::Registry cache absent or unavailable; building cold.'
      fi
    fi
    docker buildx build "${build_args[@]}" "${imports[@]}" --load -t control-room:ci .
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
    # Recheck anonymously immediately before the write, in case an owner made
    # the cache package public while the build was in progress.
    if ! cache_not_public; then
      echo '::warning::Registry cache is public or visibility is uncertain; skipping export.'
      exit 0
    fi
    # Same builder with a hot graph; do not load, push or replace the tested
    # release image. Bound the optional export so it cannot stall CI indefinitely.
    if ! timeout --kill-after=10s 120s docker buildx build "${build_args[@]}" \
        --output type=cacheonly --cache-to "type=registry,ref=$cache,mode=max,oci-mediatypes=true,image-manifest=true" .; then
      echo '::warning::Optional registry cache export failed or timed out; tested container remains valid.'
    fi
    ;;
  cleanup)
    docker buildx rm "$builder" >/dev/null 2>&1 || true
    docker logout ghcr.io >/dev/null 2>&1 || true
    rm -rf -- "$config"
    ;;
  *) echo "Unknown registry cache operation: ${1:-}" >&2; exit 2 ;;
esac
