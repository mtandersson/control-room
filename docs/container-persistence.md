# Local container persistence and ownership

The image runs the application as numeric UID **10001**, GID **10001** (not
root), with working directory `/data`. The image's `/data` is owned by that
identity with mode `0700`. A mount hides the image directory, so an arbitrary host directory or
pre-existing volume may have different ownership. SQLite also needs its parent
directory for locks and WAL sidecars. Do not mount the SQLite file by itself.

The synthetic demo requires no volume and never starts collection. Only a
reviewed explicit import or the `collect` or `scheduled-flow` subcommand writes provider
observations. The independently explicit history mount makes eligible retained
observations available to anonymous HTTP clients, not an authenticated view.
Keep the database and backups private even in that mode; never expose or copy
the entire SQLite file to a browser. Use a single application process per
database; do not run a separate importer alongside a server.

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

If transferring an existing database, stop all writers first and make a
consistent SQLite backup. A freshly created empty `touch`ed file is not a valid
initialized database; the importer or scheduled writer initializes a genuinely
new path. Inspect permissions of the database and any `-wal`/`-shm` sidecars
individually; the application UID must be able to access everything it needs.
Never delete sidecars to resolve permissions or copy only a running database's
main file. Do not use `chmod 777`, recursive broad ownership changes, or an
application running as root.

## Explicit runtime modes

The examples below use the named volume. For a bind directory, replace the
`--mount` option with the corresponding dedicated bind mount. Use host-loopback
port publication for a local demonstration. Do not publish a live server or
initiate source requests merely to test volume permissions.

**Standalone read-only history**, after a separate reviewed import and all
writers have stopped:

```sh
docker run --rm -p 127.0.0.1:8080:8080 \
  --mount type=volume,source=control-room-data,target=/data \
  -e CONTROL_ROOM_ENABLE_PUBLIC_FLOWS=1 \
  -e CONTROL_ROOM_PERSISTED_DB=/data/control-room.sqlite \
  control-room:local
```

This opens an existing valid SQLite file using SQLite's true read-only mode: no
schema migration, writer pool, journal-mode change or upstream collection. The
mount remains writable by the non-root owner because SQLite may need to open or
create WAL-index/shared-memory sidecars even for a read-only connection. A
read-only database connection is different from a read-only filesystem. For a
truly read-only mount, use a separately prepared, verified consistent snapshot
with no outstanding WAL and rollback (`DELETE`) journal mode; prepare that mode
on the **copy**, not on the original active database, using an administrator's
SQLite tools. Then mount the snapshot directory `readonly`, preserving numeric
read/traverse permissions. A WAL-mode file without accessible sidecars may fail
on a read-only mount; never weaken file permissions or remove a WAL to make it
work. For further SQLite semantics see [SQLite WAL read-only databases](https://sqlite.org/wal.html#read_only_databases).

**Standard no-key collector (explicit operator action)** combines bounded
data collection and the corresponding public retained-history routes. It
opens or initializes the same private SQLite file. The source group is fixed:
`nordic`, `neso` or `all`. There are no provider credentials, no extra
worker and no separate read-mode environment settings. This command actually
contacts the selected reviewed sources; only use it after checking the
[scheduler limits and source rights](scheduler.md#standard-no-key-collection).
The web dashboard stays synthetic unless the user selects retained historical
observations; that view is anonymous and serves only rights-cleared series.

```sh
docker run --rm -p 127.0.0.1:8080:8080 \
  --mount type=volume,source=control-room-data,target=/data \
  control-room:local collect all /data/control-room.sqlite
```

Start subsequent runs against the same dedicated volume/file. The durable
scheduled cursors resume where they succeeded; they never skip unknown gaps.
No other process should mount this database for writes while the collector is
running. The source's publication delays, reported and missing intervals and
explicit rights restrictions remain visible. No real price series is enabled.

**Scheduled writer (explicit operator action)** opens or creates the configured
database as the same non-root identity. Review the [scheduler limits and data
rights](scheduler.md) before choosing a supported source and UTC start boundary.
This command actually contacts the reviewed provider; it is not a permission
probe. The example uses a previously selected aligned `$START` within the
allowed recent pilot window and one pilot; select additional distinct sources
with a comma-separated identifier list.

```sh
# Deliberately opt in to collection only. No provider values are served by default.
docker run --rm -p 127.0.0.1:8080:8080 \
  --mount type=volume,source=control-room-data,target=/data \
  control-room:local scheduled-flow svk-se3-se4 "$START" /data/control-room.sqlite
```

To separately opt into the eligible public history routes in that same process,
add `-e CONTROL_ROOM_ENABLE_PUBLIC_FLOWS=1` and
`-e CONTROL_ROOM_PERSISTED_DB=/data/control-room.sqlite` before the image name.
The configured database path must be **identical and absolute** in both places;
there is one shared Store, not a second writer or server. The standalone reader
and the scheduler are alternative runtime modes; do not start a separate
container against the same SQLite volume concurrently. No price data or extra
rights are enabled by this choice.

Allow graceful shutdown (`docker stop` / SIGTERM) before copying, backing up,
upgrading or replacing the database. Back up via an appropriate SQLite-aware
method and test restores; database retention/backup automation remains separate
work. A Docker volume is not itself a backup.
