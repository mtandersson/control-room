#!/usr/bin/env bash
# Check SQL against the repository's own migration SQL, never an existing DB.
set -euo pipefail
cd "$(dirname "$0")/.."

# Keep this exact version in sync with SQLx in Cargo.lock.
version=0.9.1
case ${1:-} in
    version) echo "$version"; exit 0 ;;
    write) prepare=() ;;
    check) prepare=(--check) ;;
    *) echo "Usage: $0 {version|write|check}" >&2; exit 2 ;;
esac
locked=$(awk '/^name = "sqlx"$/ { getline; gsub(/"/, "", $3); print $3 }' Cargo.lock)
if [[ $locked != "$version" ]]; then
    echo "Update the SQLx CLI pin to the locked SQLx version ($locked)." >&2
    exit 1
fi
if [[ $(cargo sqlx --version) != "sqlx-cli-sqlx $version" ]]; then
    echo "Install the matching tool: cargo install --locked --version =$version --no-default-features --features sqlite sqlx-cli" >&2
    exit 1
fi

if [[ ! -f frontend/dist/index.html ]]; then
    echo 'First run npm ci --prefix frontend && npm run build --prefix frontend.' >&2
    exit 1
fi

# An explicit, fresh local SQLite URL overrides both environment and .env.
# Restrict the DB to /tmp with a private directory and unambiguous URL path.
tmp=$(mktemp -d /tmp/control-room-sqlx.XXXXXXXX)
trap 'rm -rf -- "$tmp"' EXIT
export DATABASE_URL="sqlite://$tmp/schema.sqlite"
# Use the same migration SQL files, not SQLx's migration mechanism at runtime.
# The CLI's own extra migration bookkeeping exists only in this scratch DB.
unset SQLX_OFFLINE_DIR
export SQLX_OFFLINE=false
# Honor an explicit target directory; otherwise use the repository target.
# This also lets us check the CLI's fresh cache for unused entries (the CLI
# itself merely warns about them).
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
cargo metadata --format-version 1 --locked >/dev/null
cargo sqlx database create --no-dotenv --database-url "$DATABASE_URL"
cargo sqlx migrate run --no-dotenv --database-url "$DATABASE_URL" --source src/migrations
cargo sqlx prepare "${prepare[@]}" --no-dotenv --database-url "$DATABASE_URL" -- --locked --all-targets

if [[ $1 == check ]] && ! diff -qr .sqlx "$CARGO_TARGET_DIR/sqlx-prepare-check"; then
    echo 'SQLite query metadata is out of date: run just sqlx and commit the result.' >&2
    exit 1
fi
