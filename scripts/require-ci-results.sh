#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/ci-trust.sh"
[[ $# == 4 ]] || exit 2
checks=$1 browser=$2 ordinary=$3 cached=$4
printf 'Job results: checks=%s browser=%s container=%s container-main=%s\n' "$checks" "$browser" "$ordinary" "$cached"
[[ "$checks" == success && "$browser" == success ]]
if trusted_main; then
  [[ "$ordinary" == skipped && "$cached" == success ]]
else
  [[ "$ordinary" == success && "$cached" == skipped ]]
fi
