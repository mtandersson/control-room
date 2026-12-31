#!/usr/bin/env bash
# Regenerate or verify checked-in API contracts. No source/provider is contacted.
set -euo pipefail
cd "$(dirname "$0")/.."

schema=docs/api/openapi.json
generated=frontend/src/api/generated
generator=frontend/generate-api.mjs

case ${1:-} in
    write|check) mode=$1 ;;
    *) echo "Usage: $0 {write|check}" >&2; exit 2 ;;
esac

# RustEmbed requires frontend/dist even for the Rust-only export tests. Use the
# checked-in types to bootstrap the build, not a generator inside that build.
if [[ ! -f frontend/node_modules/@hey-api/openapi-ts/package.json || ! -f frontend/dist/index.html ]]; then
    echo 'First run npm ci --prefix frontend && npm run build --prefix frontend.' >&2
    exit 1
fi

if [[ $mode == write ]]; then
    CONTROL_ROOM_WRITE_TYPES=1 cargo test --locked --lib live::api::the_page_has_the_types_of_the_answers -- --exact
    cargo test --locked --lib live::api::export_openapi -- --exact --ignored
    node "$generator" "$schema" "$generated"
else
    # Always compare; never regenerate tracked files during verification.
    unset CONTROL_ROOM_WRITE_TYPES
    cargo test --locked --lib live::api::
    tmp=$(mktemp -d)
    trap 'rm -rf -- "$tmp"' EXIT
    node "$generator" "$schema" "$tmp/generated"
    if ! diff -qr "$generated" "$tmp/generated"; then
        echo "$generated is out of date: run just types and commit the result." >&2
        exit 1
    fi
    # Generation must depend on the document, not how its path was written.
    cp "$schema" "$tmp/openapi.json"
    node "$generator" "$tmp/openapi.json" "$tmp/relocated"
    if ! diff -qr "$tmp/generated" "$tmp/relocated"; then
        echo 'Generated API client varies with the location of the contract.' >&2
        exit 1
    fi
fi
