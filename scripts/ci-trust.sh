#!/usr/bin/env bash
# Caller and reusable workflow must both enforce this same boundary.
trusted_main() {
  [[ ${GITHUB_REPOSITORY:-} == mtandersson/control-room &&
     ${GITHUB_EVENT_NAME:-} == push && ${GITHUB_REF:-} == refs/heads/main ]]
}

# Public readers never have a registry login or cache export. Fork PRs targeting
# this public repository have the base repo context and only read access.
public_cache_ci() {
  [[ ${GITHUB_REPOSITORY:-} == mtandersson/control-room ]] || return 1
  trusted_main || [[ ${GITHUB_EVENT_NAME:-} == pull_request && ${GITHUB_REF:-} == refs/pull/*/merge ]] ||
    [[ ${GITHUB_EVENT_NAME:-} == push && ${GITHUB_REF:-} == refs/tags/v* ]]
}
