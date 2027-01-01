#!/usr/bin/env bash
# Only the already built and smoke-tested native executable is transferred.
# GitHub downloads the named artifact from THIS run; this verifies its exact
# SHA and bytes before restoring execute permission. It is never published.
set -euo pipefail

mode=${1:?pack or verify required}
path=${2:?binary (pack) or artifact directory (verify) required}
sha=${3:?commit SHA required}
[[ "$sha" =~ ^[0-9a-f]{40}$ ]] || { echo 'Invalid revision' >&2; exit 1; }
manifest() {
  printf 'revision %s\nsha256 %s\n' "$sha" "$(sha256sum "$1" | cut -d' ' -f1)"
}
case "$mode" in
  pack)
    dir=${4:?artifact directory required}
    [[ -f "$path" && ! -L "$path" && -x "$path" ]]
    mkdir -m 700 "$dir"
    install -m 0644 "$path" "$dir/control-room"
    manifest "$dir/control-room" > "$dir/manifest"
    ;;
  verify)
    [[ -d "$path" && ! -L "$path" ]]
    [[ -f "$path/control-room" && ! -L "$path/control-room" && -f "$path/manifest" && ! -L "$path/manifest" ]]
    [[ $(find "$path" -mindepth 1 -maxdepth 1 -printf '.' | wc -c) == 2 ]]
    cmp -s "$path/manifest" <(manifest "$path/control-room") || { echo 'Artifact revision or checksum mismatch' >&2; exit 1; }
    chmod 0755 "$path/control-room"
    ;;
  *) echo "Unknown mode: $mode" >&2; exit 2 ;;
esac
