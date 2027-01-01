#!/usr/bin/env bash
# Use invented bytes for artifact integrity negative cases; actual browser
# tests run a freshly built executable, separately.
set -euo pipefail
script=$(dirname "$0")/browser-artifact.sh
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
sha=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
other=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
printf 'invented bytes\n' > "$work/binary"
chmod +x "$work/binary"
bash "$script" pack "$work/binary" "$sha" "$work/artifact"
[[ ! -x "$work/artifact/control-room" ]]
bash "$script" verify "$work/artifact" "$sha"
[[ -x "$work/artifact/control-room" ]]
if bash "$script" verify "$work/artifact" "$other"; then exit 1; fi
printf 'changed bytes\n' >> "$work/artifact/control-room"
if bash "$script" verify "$work/artifact" "$sha"; then exit 1; fi
rm "$work/artifact/control-room"
ln -s "$work/binary" "$work/artifact/control-room"
if bash "$script" verify "$work/artifact" "$sha"; then exit 1; fi
rm "$work/artifact/control-room"
cp "$work/binary" "$work/artifact/control-room"
: > "$work/artifact/unexpected"
if bash "$script" verify "$work/artifact" "$sha"; then exit 1; fi
echo 'Browser artifact SHA, checksum, permission, symlink and unexpected file checks passed.'
