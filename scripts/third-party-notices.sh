#!/bin/sh
# Append the licence and notice files of each listed package to a notices file.
# Usage: third-party-notices.sh OUTPUT PACKAGE_DIR...
# A package that ships no such file needs third-party/<name>-LICENSE, otherwise
# the build fails so that a new dependency cannot lose its notice unnoticed.
set -eu
output=$1
shift
overrides=$(cd "$(dirname "$0")/../third-party" && pwd)
for dir in "$@"; do
  # Crate directories end in -X.Y.Z; npm directories do not.
  name=$(basename "$dir" | sed 's/-[0-9][0-9]*\.[0-9].*$//')
  files=$(find "$dir" -path "$dir/node_modules" -prune -o -type f \
    \( -iname 'licen[cs]e*' -o -iname 'copying*' -o -iname 'copyright*' \
       -o -iname 'notice*' -o -iname 'unlicense*' \) ! -name '*.rs' -print | sort)
  if [ -z "$files" ]; then
    files="$overrides/$name-LICENSE"
    [ -f "$files" ] || { echo "No licence text for $name" >&2; exit 1; }
  fi
  for file in $files; do
    printf '\n\n===== %s: %s =====\n\n' "$name" "$(basename "$file")" >>"$output"
    cat "$file" >>"$output"
  done
done
