# Start the frontend with HMR and rebuild the API on Rust changes.
dev:
    #!/usr/bin/env bash
    set -euo pipefail
    installed=frontend/node_modules/.package-lock.json
    if [[ ! -x frontend/node_modules/.bin/vite || frontend/package-lock.json -nt $installed || frontend/package.json -nt $installed ]]; then
        npm ci --prefix frontend
    fi

    # RustEmbed needs the asset directory even when Vite serves the UI.
    if [[ ! -f frontend/dist/index.html ]]; then
        npm run build --prefix frontend
    fi
    cargo build --locked

    export CONTROL_ROOM_BIND=127.0.0.1:8080
    watchexec --restart --watch src --watch Cargo.toml --watch Cargo.lock -- cargo run --locked &
    backend=$!
    trap 'kill "$backend" ${frontend:-} 2>/dev/null || true; wait' EXIT
    (cd frontend && exec node node_modules/vite/bin/vite.js --host 127.0.0.1 --port 5173 --strictPort) &
    frontend=$!
    wait -n

# Move the map's arrows by dragging them; saves to flow-arrows.json.
arrows:
    #!/usr/bin/env bash
    set -euo pipefail
    installed=frontend/node_modules/.package-lock.json
    if [[ ! -x frontend/node_modules/.bin/vite || frontend/package-lock.json -nt $installed || frontend/package.json -nt $installed ]]; then
        npm ci --prefix frontend
    fi
    cd frontend && exec node node_modules/vite/bin/vite.js --config arrow-editor/vite.config.ts

# Regenerate the API contracts after a change to routes or responses.
types:
    bash scripts/api-contract.sh write

# Verify the checked-in contracts without rewriting any files.
check-types:
    bash scripts/api-contract.sh check

# Regenerate compile-checked SQL metadata from a fresh database.
sqlx:
    bash scripts/sqlx-contract.sh write

# Verify compile-checked SQL metadata without rewriting it.
check-sqlx:
    bash scripts/sqlx-contract.sh check

# Regenerate the static source descriptions after changing the reviewed grants.
sources:
    cargo test --locked --lib rights::private_live::tests::export_source_catalog -- --exact --ignored
