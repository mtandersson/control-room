# Local container persistence and ownership

The image runs the application as numeric UID **10001**, GID **10001** (not
root), with working directory `/data`. The image's `/data` is owned by that
identity with mode `0700`. A mount hides the image directory, so an arbitrary host directory or
pre-existing volume may have different ownership. SQLite also needs its parent
directory for locks and WAL sidecars. Do not mount the SQLite file by itself.

The server stores what it reads in [one file](database.md). Keep that file and its backups private, and run one process
per file.

## Recommended: dedicated named volume

These commands assume a locally built image tagged `control-room:local`.
Use a new volume exclusively for this application. Docker normally initializes
an empty named volume from the image directory (including its ownership and mode; see [Docker volumes](https://docs.docker.com/engine/storage/volumes/)). An empty volume may be initialized again on later mounts, hence the image directory itself has mode `0700`:

```sh
docker volume create control-room-data
# Check the actual application identity and writable private directory.
# Mount only this newly dedicated volume. No provider traffic is needed.
docker run --rm --network none \
  --mount type=volume,source=control-room-data,target=/data \
  --entrypoint /bin/sh control-room:local -ec '
    test "$(id -u)" = 10001
    test "$(id -g)" = 10001
    test -w /data
    test -x /data
    chmod 0700 /data
    umask 077
    probe=$(mktemp /data/.permission-probe.XXXXXX)
    trap '\''rm -f -- "$probe"'\'' EXIT
    test "$(stat -c "%a" "$probe")" = 600
  '
```

Do not use `volume-nocopy` for initial setup unless provisioning ownership
separately. If the probe fails because a **new, empty, dedicated** volume has
wrong ownership, a one-time privileged *directory setup* (not an application
launch as root) can initialize that directory, then repeat the non-root probe:

```sh
docker run --rm --network none --user 0:0 \
  --mount type=volume,source=control-room-data,target=/data \
  --entrypoint /bin/sh control-room:local -ec '
    entries=$(ls -A /data)
    test -z "$entries"
    chown 10001:10001 /data
    chmod 0700 /data
  '
```

The empty check intentionally rejects reused data volumes. For such a volume,
stop all users and have the storage administrator review ownership of only the
dedicated app directory, existing database and its SQLite sidecars; do not
blindly recursively change an existing volume's permissions. With rootless
Docker, user namespaces, remote volume plugins or mandatory access controls,
container UID/GID mappings and mount policy may differ from host numeric IDs.
Use the container-side probe and the administrator's mapped ownership/label
configuration; do not bypass the issue with a root application or public modes.

## Alternative: dedicated local bind directory

Prepare a new empty directory outside the source checkout. The following example
is for a local **rootful engine without user-namespace remapping**. Change only
that dedicated directory, after confirming it contains no other data:

```sh
DATA_DIR="$HOME/.local/share/control-room/container-data"
mkdir -p "$(dirname "$DATA_DIR")"
# mkdir without -p fails if this directory already exists.
mkdir -m 0700 "$DATA_DIR" || exit 1
entries=$(ls -A "$DATA_DIR") || exit 1
test -z "$entries" || exit 1
sudo chown 10001:10001 "$DATA_DIR"
# Use --mount (unlike -v, it fails when the source directory is absent).
docker run --rm --network none \
  --mount "type=bind,source=$DATA_DIR,target=/data" \
  --entrypoint /bin/sh control-room:local -ec '
    test "$(id -u)" = 10001
    test "$(id -g)" = 10001
    test -w /data
    test -x /data
  '
```

The host owner may no longer directly traverse a `0700` directory owned by the
container UID; manage it with narrowly scoped administrative access or a
reviewed ACL rather than changing the directory to world-writable/readable. On
rootless/remapped engines, use the mapped IDs (not an assumed host UID 10001),
or prefer the named volume. A writable mount should remain a private local
filesystem suitable for SQLite WAL; do not use a shared network filesystem.

When moving an existing database, stop the server first or make a copy with
SQLite's own backup, such as `VACUUM INTO`. Copying only the main file of a running
database can lose recent changes. Never delete `-wal` or `-shm` files, use
`chmod 777` or run the application as root to get around a permission problem.

[Private live view](private-live.md#settings-in-env) has the command to run it with
a volume.

## Recovery drill

See [the private backup and recovery runbook](database.md#private-backup-and-recovery)
for capture, checks, retention, migrations and rollback. Work with a stopped
database or a consistent SQLite snapshot, not an isolated main file from a
running WAL instance.

For example, after preparing a **new empty dedicated** named volume according
to the ownership check above, with a private backup file and an already
verified image digest:

```sh
# Substitute the actual values. The absolute backup file must be readable by
# the mapped non-root app identity, without making personal data world-readable.
IMAGE='ghcr.io/mtandersson/control-room@sha256:<verified-new-image-digest>'
VOLUME='control-room-rehearsal'
SNAPSHOT='/private/backups/verified.sqlite'
docker volume create "$VOLUME"
docker run --rm --network none \
  --mount "type=volume,source=$VOLUME,target=/data" \
  --mount "type=bind,source=$SNAPSHOT,target=/backup.sqlite,readonly" \
  --entrypoint /bin/sh "$IMAGE" -ec '
    test "$(id -u):$(id -g)" = 10001:10001
    test -z "$(ls -A /data)"
    umask 077
    cat /backup.sqlite > /data/restore.sqlite
    test "$(stat -c %a /data/restore.sqlite)" = 600
  '
docker run --rm --network none \
  --mount "type=volume,source=$VOLUME,target=/data" \
  -e CONTROL_ROOM_DATABASE=/data/restore.sqlite \
  -e CONTROL_ROOM_MIGRATE_ONLY=1 "$IMAGE"
```

If ownership or permissions prevent the copy, the storage administrator can
grant narrow access for this dedicated rehearsal; never weaken the source
backup's privacy to make the example work. Run the current image offline on
the copied volume to review values. To roll back, create **another new volume**
from the pre-migration snapshot and use the exact older verified image without
the migrate-only setting. Never attach these rehearsal volumes to a production
instance. Prefer a digest pin over a moving tag.

The container CI smoke exercises this path with a v2 schema (the one shipped
by v0.8.0), invented retained observations, repeated offline restarts,
an independent restored volume and disk exhaustion in a small isolated
tmpfs. To run it manually with a locally built candidate and optionally a
previous release image you have already verified and pulled:

```sh
bash scripts/database-container-smoke.sh control-room:local
# Include an exact older image by digest to exercise actual older binary startup:
bash scripts/database-container-smoke.sh control-room:local \
  "ghcr.io/mtandersson/control-room@sha256:<verified-older-image-digest>"
```

These tests create and clean up their own unnamed scratch volumes; no
deployment, production data, provider traffic or remote writes are involved.
For the exact previous-release and candidate image rehearsal with v4 → v5
historical API and rollback assertions, see [stable release acceptance](release-acceptance.md#installation-data-rights-and-intentional-publish).
