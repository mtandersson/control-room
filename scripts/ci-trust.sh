#!/usr/bin/env bash
# Caller and reusable workflow must both enforce this same boundary.
trusted_main() {
  [[ ${GITHUB_REPOSITORY:-} == mtandersson/control-room &&
     ${GITHUB_EVENT_NAME:-} == push && ${GITHUB_REF:-} == refs/heads/main ]]
}
