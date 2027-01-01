#!/usr/bin/env bash
# An entirely invented retained database, never a deployment volume. The v2
# schema is the one shipped in v0.8.0. An optional local, digest-verified older
# image exercises actual rollback as well as schema validation.
set -euo pipefail
image=${1:?candidate image required}
old_image=${2:-}
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
volume=''
restored=''
id=''
cleanup() {
  if [[ -n "$id" ]]; then docker rm -f "$id" >/dev/null 2>&1 || true; fi
  if [[ -n "$volume" ]]; then docker volume rm "$volume" >/dev/null 2>&1 || true; fi
  if [[ -n "$restored" ]]; then docker volume rm "$restored" >/dev/null 2>&1 || true; fi
  rm -rf -- "$work"
}
trap cleanup EXIT
# No private data: create a stopped, self-contained SQLite v2 fixture.
python3 - "$root" "$work" <<'PY'
import pathlib, sqlite3, sys
root, work = map(pathlib.Path, sys.argv[1:])
fixture = work / "v2.sqlite"
with sqlite3.connect(fixture) as con:
    for name in ("0001_initial.sql", "0002_schema_migrations.sql"):
        con.executescript((root / "src/migrations" / name).read_text())
    con.executescript("""
        PRAGMA application_id=1131703378;
        PRAGMA user_version=2;
        INSERT INTO schema_migrations VALUES(2, 1799996400, '0.8.0');
        INSERT INTO series VALUES(1,'physical_flow','border','SE3','SE4','','synthetic','MW');
        INSERT INTO observations VALUES(1,1799996400,1800000000,0.0,0,1800000001);
        INSERT INTO observations VALUES(1,1800000000,1800003600,-7.5,1,1800003601);
        INSERT INTO fetches VALUES('invented',1800003601,1800003601,0,1799996400,1800003600);
    """)
    assert con.execute("PRAGMA integrity_check").fetchone() == ("ok",)
# This file contains synthetic data only. Bind mount only this file, readonly,
# so the numeric non-root UID in the image can seed its dedicated private volume.
fixture.chmod(0o444)
PY
volume=$(docker volume create)
restored=$(docker volume create)
mount_volume() {
  printf 'type=volume,source=%s,target=/data' "$1"
}
seed() {
  docker run --rm --network none --mount "$(mount_volume "$1")" \
    --mount "type=bind,source=$2,target=/input.sqlite,readonly" \
    --entrypoint /bin/sh "$image" -ec '
      test "$(id -u):$(id -g)" = 10001:10001
      test "$(stat -c "%u:%g %a" /data)" = "10001:10001 700"
      test -z "$(ls -A /data)"
      umask 077
      cat /input.sqlite > /data/fixture.sqlite
      test "$(stat -c %a /data/fixture.sqlite)" = 600
    '
}
# No server using the volume is running when copying these files. Reject an
# uncheckpointed WAL instead of copying only the main file and losing data.
copy_stopped() {
  docker run --rm --network none --mount "$(mount_volume "$1")" \
    --entrypoint /bin/sh "$image" -ec '
      path="/data/$1"
      test ! -s "$path-wal"
      test "$(stat -c %a "$path")" = 600
      cat "$path"
    ' -- "$2" > "$3"
}
offline_restart() {
  id=$(docker run -d --network none --mount "$(mount_volume "$1")" \
    -e CONTROL_ROOM_OFFLINE=1 -e CONTROL_ROOM_DATABASE=/data/fixture.sqlite \
    -e CONTROL_ROOM_BIND=127.0.0.1:8080 "$2")
  local ready=false
  for _ in $(seq 1 50); do
    # The startup log can appear before graceful shutdown is installed.
    # Require a real successful readiness request from within the isolated
    # network namespace (Debian's Bash TCP support, no exposed host port).
    if docker exec "$id" /bin/bash -ec '
      exec 3<>/dev/tcp/127.0.0.1/8080
      printf "GET /health/ready HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n" >&3
      IFS= read -r -t 2 status <&3
      [[ "$status" == HTTP/1.1\ 200\ * ]]
      cat <&3 >/dev/null
    ' >/dev/null 2>&1; then
      ready=true
      break
    fi
    if [[ $(docker inspect -f '{{.State.Running}}' "$id") != true ]]; then break; fi
    sleep 0.1
  done
  if [[ "$ready" != true ]]; then docker logs "$id"; return 1; fi
  docker stop -t 10 "$id" >/dev/null
  if [[ $(docker inspect -f '{{.State.ExitCode}}' "$id") != 0 ]]; then
    echo 'Recovery fixture did not stop gracefully after readiness' >&2
    docker logs "$id" >&2
    return 1
  fi
  docker rm "$id" >/dev/null
  id=''
}
seed "$volume" "$work/v2.sqlite"
copy_stopped "$volume" fixture.sqlite "$work/before.sqlite"
cmp "$work/v2.sqlite" "$work/before.sqlite"
# Inspection must reject the old schema rather than silently migrate it.
if docker run --rm --network none --mount "$(mount_volume "$volume")" \
    -e CONTROL_ROOM_OFFLINE=1 -e CONTROL_ROOM_DATABASE=/data/fixture.sqlite \
    -e CONTROL_ROOM_BIND=127.0.0.1:0 "$image" > "$work/refusal.log" 2>&1; then
  echo 'Offline accepted the old schema' >&2
  exit 1
fi
grep -q 'offline inspection requires the current schema' "$work/refusal.log"
copy_stopped "$volume" fixture.sqlite "$work/refused.sqlite"
cmp "$work/before.sqlite" "$work/refused.sqlite"
docker run --rm --network none --mount "$(mount_volume "$volume")" \
  --entrypoint /bin/sh "$image" -ec 'test ! -e /data/fixture.sqlite.v2.bak'
# Explicit migrations have no HTTP listener or provider traffic.
docker run --rm --network none --mount "$(mount_volume "$volume")" \
  -e CONTROL_ROOM_MIGRATE_ONLY=1 -e CONTROL_ROOM_DATABASE=/data/fixture.sqlite "$image" \
  > "$work/migrate.log" 2>&1
grep -q 'Database setup/migration complete' "$work/migrate.log"
if grep -q '^Control Room: http://' "$work/migrate.log"; then exit 1; fi
copy_stopped "$volume" fixture.sqlite "$work/migrated.sqlite"
copy_stopped "$volume" fixture.sqlite.v2.bak "$work/backup.sqlite"
for _ in 1 2; do
  offline_restart "$volume" "$image"
  copy_stopped "$volume" fixture.sqlite "$work/restarted.sqlite"
  cmp "$work/migrated.sqlite" "$work/restarted.sqlite"
done
# Restore the snapshot into a NEW volume; never on top of current WAL files.
chmod 0444 "$work/backup.sqlite"
seed "$restored" "$work/backup.sqlite"
if [[ -n "$old_image" ]]; then
  offline_restart "$restored" "$old_image"
fi
copy_stopped "$restored" fixture.sqlite "$work/restored.sqlite"
# Verify exact retained logical values and metadata across all copies.
python3 - "$root" "$work" <<'PY'
import pathlib, sqlite3, sys
root, work = map(pathlib.Path, sys.argv[1:])
latest = len(list((root / "src/migrations").glob("*.sql")))
def inspect(name, version):
    with sqlite3.connect((work / name).as_uri() + "?mode=ro", uri=True) as db:
        assert db.execute("PRAGMA application_id").fetchone() == (0x43746c52,)
        assert db.execute("PRAGMA user_version").fetchone() == (version,)
        assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
        assert db.execute("PRAGMA foreign_key_check").fetchall() == []
        assert db.execute("SELECT version FROM schema_migrations ORDER BY version").fetchall() == [(i,) for i in range(1, version + 1)]
        return [
            db.execute("SELECT id,measure,area_kind,area,to_area,variant,source,unit FROM series ORDER BY id").fetchall(),
            db.execute("SELECT series_id,start_s,end_s,value,estimated,written_s FROM observations ORDER BY series_id,start_s").fetchall(),
            db.execute("SELECT job,attempted_s,succeeded_s,failed,covered_from_s,covered_to_s FROM fetches ORDER BY job").fetchall(),
        ]
expected = inspect("before.sqlite", 2)
for name, version in (("backup.sqlite", 2), ("restored.sqlite", 2), ("migrated.sqlite", latest), ("restarted.sqlite", latest)):
    assert inspect(name, version) == expected, name
PY
# An isolated, deliberately full tmpfs (not the host filesystem) forces a
# failed pre-migration backup as the actual non-root app. The original
# fixture must remain intact, and no completed backup may exist.
docker run --rm --network none \
  --tmpfs /scratch:rw,size=1m,mode=0700,uid=10001,gid=10001 \
  --mount "type=bind,source=$work/v2.sqlite,target=/input.sqlite,readonly" \
  --entrypoint /bin/sh "$image" -ec '
    umask 077
    cat /input.sqlite > /scratch/fixture.sqlite
    before=$(sha256sum /scratch/fixture.sqlite)
    dd if=/dev/zero of=/scratch/fill bs=4096 2>/dev/null || true
    if CONTROL_ROOM_MIGRATE_ONLY=1 CONTROL_ROOM_DATABASE=/scratch/fixture.sqlite \
        /usr/local/bin/control-room > /data/migration-error 2>&1; then
      echo "Migration on full disk unexpectedly succeeded" >&2
      exit 1
    fi
    grep -Ei "database or disk is full|No space left on device" /data/migration-error
    test "$before" = "$(sha256sum /scratch/fixture.sqlite)"
    test ! -e /scratch/fixture.sqlite.v2.bak
    test -z "$(find /scratch -name ".control-room-backup-*" -print)"
  '
echo 'Database container recovery smoke passed.'
