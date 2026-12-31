FROM node:26-bookworm-slim AS frontend
WORKDIR /app/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci
COPY frontend/index.html frontend/tsconfig.json frontend/vite.config.ts ./
COPY frontend/src/ ./src/
RUN npm run check && npm run build
COPY LICENSE /app/LICENSE
COPY third-party/ /app/third-party/
COPY scripts/third-party-notices.sh /app/scripts/
# svelte, esm-env and Vite's helpers are dev dependencies that end up in the bundle.
# @hey-api/openapi-ts contributes checked-in generated client runtime code.
RUN notices=dist/third-party-licenses.txt \
    && deps=$(npm ls --omit=dev --all --parseable) \
    && { echo 'Control Room'; echo; cat ../LICENSE; \
         printf '\n\n===== vite =====\n\n'; \
         sed '/^# Licenses of bundled dependencies/,$d' node_modules/vite/LICENSE.md; \
       } >"$notices" \
    && sh ../scripts/third-party-notices.sh "$notices" src/dashboard/assets \
       node_modules/svelte node_modules/esm-env node_modules/@hey-api/openapi-ts \
       $(echo "$deps" | tail -n +2)

FROM rust:1.100-bookworm AS backend
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY .cargo/config.toml .cargo/config.toml
COPY .sqlx/query-*.json .sqlx/
COPY src/ src/
COPY frontend/src/dashboard/zone-catalog.json frontend/src/dashboard/zone-catalog.json
COPY --from=frontend /app/frontend/dist frontend/dist/
COPY third-party/ third-party/
COPY scripts/third-party-notices.sh scripts/
# Extend the notices before the build so that the executable embeds them.
# Fetched crates are a superset of the linked ones (includes build and test).
RUN cargo fetch --locked --target "$(rustc -vV | sed -n 's/^host: //p')" \
    && sh scripts/third-party-notices.sh frontend/dist/third-party-licenses.txt \
       "$CARGO_HOME"/registry/src/*/* \
    && { printf '\n\n===== Rust standard library =====\n\n'; \
         cat "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html"; \
       } >>frontend/dist/third-party-licenses.txt \
    && cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 controlroom \
    && useradd --system --uid 10001 --gid controlroom --no-create-home controlroom \
    && mkdir -m 0700 /data && chown controlroom:controlroom /data
COPY --from=backend /app/target/release/control-room /usr/local/bin/control-room
COPY --from=backend /app/frontend/dist/third-party-licenses.txt /usr/share/doc/control-room/
COPY LICENSE /usr/share/doc/control-room/
USER 10001:10001
WORKDIR /data
ENV CONTROL_ROOM_BIND=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/control-room"]
