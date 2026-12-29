FROM node:24-bookworm-slim AS frontend
WORKDIR /app/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci
COPY frontend/index.html frontend/tsconfig.json frontend/vite.config.ts ./
COPY frontend/src/ ./src/
RUN npm run check && npm run build

FROM rust:1.100-bookworm AS backend
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
COPY migrations/ migrations/
COPY --from=frontend /app/frontend/dist frontend/dist/
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 controlroom \
    && useradd --system --uid 10001 --gid controlroom --no-create-home controlroom \
    && mkdir -m 0700 /data && chown controlroom:controlroom /data
COPY --from=backend /app/target/release/control-room /usr/local/bin/control-room
USER 10001:10001
WORKDIR /data
ENV CONTROL_ROOM_BIND=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/control-room"]
