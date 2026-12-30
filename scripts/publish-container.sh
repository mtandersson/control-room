#!/usr/bin/env bash
# Called only by the trusted, serialized, successful CI publish job after
# loading that run's tested container artifact. Re-check the publication
# scope and revision here before any registry operation.
set -euo pipefail

if [[ "${GITHUB_REPOSITORY:-}" != mtandersson/control-room ||
      "${GITHUB_EVENT_NAME:-}" != push ]]; then
  echo 'Skipping publication outside the trusted repository push.'
  exit 0
fi

if [[ "${GITHUB_REF:-}" == refs/heads/main ]]; then
  tag=latest
elif [[ "${GITHUB_REF:-}" =~ ^refs/tags/(v(0|[1-9][0-9]*)[.](0|[1-9][0-9]*)[.](0|[1-9][0-9]*))$ ]]; then
  tag="${BASH_REMATCH[1]}"
else
  echo 'Skipping publication for a ref other than main or a stable version tag.'
  exit 0
fi

if [[ ! "${GITHUB_SHA:-}" =~ ^[0-9a-f]{40}$ ]]; then
  echo 'Invalid CI revision.' >&2
  exit 1
fi

image=ghcr.io/mtandersson/control-room
tested=control-room:ci
revision=$(docker image inspect --format '{{ index .Config.Labels "org.opencontainers.image.revision" }}' "$tested")
if [[ "$revision" != "$GITHUB_SHA" ]]; then
  echo 'Tested image revision does not match this CI run.' >&2
  exit 1
fi

printf '%s\n' "${GH_TOKEN:?missing GitHub token}" |
  docker login ghcr.io -u "${GITHUB_ACTOR:?missing GitHub actor}" --password-stdin

if [[ "$tag" == latest ]]; then
  docker tag "$tested" "$image:latest"
  # This is inside the main publisher's concurrency group, immediately before
  # its push. An older, slower CI run must not overwrite a newer main image.
  head=$(gh api "repos/$GITHUB_REPOSITORY/git/ref/heads/main" --jq .object.sha)
  if [[ ! "$head" =~ ^[0-9a-f]{40}$ ]]; then
    echo 'Could not verify the current main revision.' >&2
    exit 1
  fi
  if [[ "$head" != "$GITHUB_SHA" ]]; then
    echo 'Skipping superseded main publication.'
    exit 0
  fi
  docker push "$image:latest"
else
  # Preserve versioned releases' existing full revision and stable version
  # aliases. Release-tag runs never modify the rolling latest alias.
  docker tag "$tested" "$image:sha-$GITHUB_SHA"
  docker push "$image:sha-$GITHUB_SHA"
  docker tag "$tested" "$image:$tag"
  docker push "$image:$tag"
fi
