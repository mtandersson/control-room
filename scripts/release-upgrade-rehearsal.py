#!/usr/bin/env python3
"""Rehearse supported SQLite upgrades/rollback using invented data and pinned images.

This is an operator/release test, not a production migration tool. Pull the
verified published manifests separately. Every container has --network none;
no host ports, deployment volumes, configuration or provider keys are used.
"""

import argparse
from contextlib import closing
from datetime import datetime, timezone
import hashlib
import http.client
import io
import json
import os
from pathlib import Path
import re
import sqlite3
import subprocess
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[1]
START = 1798624800  # invented observations for 2026-12-30 10:00 UTC
REPO = "ghcr.io/mtandersson/control-room"
OWNER_LABEL = "org.control-room.release-rehearsal"


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def command(*args, check=True, timeout=60):
    result = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False, timeout=timeout)
    if check and result.returncode:
        raise RuntimeError(f"{args[0]} {args[1]} exited {result.returncode}: "
                           + result.stderr.decode(errors="replace"))
    return result


def docker(*args, check=True, timeout=60):
    return command("docker", *args, check=check, timeout=timeout)


def image_evidence(image, revision):
    require(re.fullmatch(re.escape(REPO) + r"@sha256:[0-9a-f]{64}", image),
            "Use a locally pulled immutable Control Room manifest digest, not a tag.")
    require(re.fullmatch(r"[0-9a-f]{40}", revision), "Supply the full expected Git revision.")
    fmt = ('{{json .RepoDigests}}\n{{index .Config.Labels "org.opencontainers.image.revision"}}'
           '\n{{.Id}}\n{{.Config.User}}\n{{.Os}}/{{.Architecture}}')
    digests, actual, image_id, uid, platform = docker("image", "inspect", "--format", fmt, image).stdout.decode().splitlines()
    require(image in json.loads(digests), "Pulled manifest digest does not match the requested image.")
    require(actual == revision, "Published image revision does not match expected Git revision.")
    require(uid == "10001:10001", "Image must run under the documented non-root UID/GID.")
    require(platform == "linux/amd64", "This rehearsal expects the published Linux amd64 platform.")
    return dict(image=image, revision=revision, image_id=image_id, user=uid, platform=platform)


def migrations(revision, expected):
    paths = command("git", "-C", str(ROOT), "ls-tree", "-r", "--name-only", revision,
                    "src/migrations").stdout.decode().splitlines()
    paths = sorted(p for p in paths if p.endswith(".sql"))
    require(len(paths) == expected, f"This rehearsal expects schema {expected}; review for a new schema.")
    return [command("git", "-C", str(ROOT), "show", f"{revision}:{p}").stdout.decode() for p in paths]


def fixture(path, scripts):
    with closing(sqlite3.connect(path)) as con, con:
        for script in scripts:
            con.executescript(script)
        con.executescript("PRAGMA application_id=1131703378; PRAGMA user_version=4;")
        con.executemany("INSERT INTO schema_migrations VALUES(?,?,?)",
                        [(2, START, "0.8.0"), (3, START, "0.9.0"), (4, START, "0.9.0")])
        con.executemany("INSERT INTO series VALUES(?,?,?,?,?,?,?,?)", [
            (1, "physical_flow", "border", "SE3", "SE4", "", "svk", "MW"),
            (2, "physical_flow", "border", "SE3", "SE4", "", "rebase-entsoe", "MW"),
            (3, "day_ahead_price", "zone", "MD", "", "", "opem", "EUR/MWh"),
        ])
        con.executemany("INSERT INTO observations VALUES(?,?,?,?,?,?)", [
            (1, START, START+900, 0.0, 0, START+901),
            (1, START+900, START+1800, -7.5, 1, START+1801),
            (2, START, START+900, 99.0, 0, START+902),
            (3, START, START+900, 50.0, 0, START+902),
        ])
        con.execute("INSERT INTO fetches VALUES(?,?,?,?,?,?)",
                    ("invented", START+1801, START+1801, 0, START, START+1800))
        con.execute("INSERT INTO frequency_samples VALUES(?,?,?,?,?)",
                    ("NSA", "rebase-svk", START, START*10**9, 50.01))


def inspect(path, version):
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        require(db.execute("PRAGMA user_version").fetchone() == (version,), "Wrong schema version.")
        require(db.execute("PRAGMA application_id").fetchone() == (0x43746c52,), "Wrong application ID.")
        require(db.execute("PRAGMA integrity_check").fetchall() == [("ok",)], "Integrity check failed.")
        require(not db.execute("PRAGMA foreign_key_check").fetchall(), "Foreign key check failed.")
        require(db.execute("SELECT version FROM schema_migrations ORDER BY version").fetchall()
                == [(i,) for i in range(1, version+1)], "Wrong migration ledger.")
        rows = [db.execute(q).fetchall() for q in (
            "SELECT * FROM series ORDER BY id",
            "SELECT series_id,start_s,end_s,value,estimated,written_s FROM observations ORDER BY series_id,start_s",
            "SELECT * FROM fetches ORDER BY job",
            "SELECT * FROM frequency_samples ORDER BY area,source,minute_s",
        )]
        if version >= 5:
            require(db.execute("SELECT series_id,grid_interval_unverified FROM observations "
                               "ORDER BY series_id,start_s").fetchall() == [(1,0),(1,0),(2,1),(3,0)],
                    "Unexpected legacy interval provenance.")
        if version >= 6:
            require([column[1] for column in db.execute("PRAGMA table_info(source_cooldowns)")]
                    == ["host", "not_before_s", "streak", "uncertain"], "Unexpected cooldown schema.")
        if version >= 7:
            require(db.execute("SELECT name FROM sqlite_schema WHERE type='index' AND name LIKE 'observations_explorer_%' ORDER BY name").fetchall()
                    == [("observations_explorer_status",), ("observations_explorer_value",), ("observations_explorer_written",)],
                    "Missing explorer sort indexes.")
        return rows


# Invented accepted host states, no provider connection. Known finite/maximum
# Retry-After deadlines and an unresolved reservation are distinct persisted
# records, including the shared maximum second with different uncertainty.
# The production gate's network-free tests verify its decision logic; this
# rehearsal verifies durable storage only, not sudden OS/power-loss safety.
COOLDOWN_STATES = (
    ("known", ("api.energidataservice.dk", START+86400, 2, 0)),
    ("known-max", ("api.energidataservice.dk", 8210266876799, 2, 0)),
    ("unresolved", ("api.energidataservice.dk", 8210266876799, 0, 1)),
)


def cooldown_rows(path):
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        return db.execute("SELECT host,not_before_s,streak,uncertain FROM source_cooldowns ORDER BY host").fetchall()


def cooldown_fixture(source, destination, row):
    require(row in dict(COOLDOWN_STATES).values(), "Only known invented cooldown states may be seeded.")
    require(not destination.exists(), "Cooldown fixture must be a new stopped synthetic copy.")
    require(cooldown_rows(source) == [], "Migrated cooldown table must be initially empty.")
    destination.write_bytes(source.read_bytes())
    with closing(sqlite3.connect(destination)) as db:
        with db:
            db.execute("INSERT INTO source_cooldowns VALUES(?,?,?,?)", row)
    wal = destination.with_name(destination.name + "-wal")
    require(not wal.exists() or wal.stat().st_size == 0, "Cooldown snapshot is not checkpointed.")
    require(cooldown_rows(destination) == [row], "Invented cooldown was not stored.")


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


class SocketResponse:
    def __init__(self, data):
        self.data = data

    def makefile(self, *_args, **_kwargs):
        return io.BytesIO(self.data)


def request(name, method, path, body=None, timeout=10):
    payload = "" if body is None else json.dumps(body, separators=(",", ":"))
    # Debian Bash TCP, no host port or external network. HTTPResponse handles
    # either Content-Length or chunked transfer, unlike splitting on a blank line.
    script = r'''exec 3<>/dev/tcp/127.0.0.1/8080
printf "%s %s HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n" "$1" "$2" >&3
if [[ -n "$3" ]]; then
    printf "Content-Type: application/json\r\nContent-Length: %s\r\n\r\n%s" "${#3}" "$3" >&3
else
    printf "\r\n" >&3
fi
cat <&3'''
    data = docker("exec", name, "/bin/bash", "-ec", script, "--", method, path, payload, timeout=timeout).stdout
    response = http.client.HTTPResponse(SocketResponse(data))
    response.begin()
    raw = response.read()
    require(response.status == 200, f"{path} returned {response.status}: {raw[:300]!r}")
    return json.loads(raw)


class Rehearsal:
    def __init__(self, args, directory):
        self.old, self.new, self.directory = args.previous_image, args.candidate_image, directory
        self.token = uuid.uuid4().hex
        self.prefix = "control-room-rehearsal-" + self.token[:12]
        self.label = f"{OWNER_LABEL}={self.token}"
        self.upgrade, self.restore = self.prefix+"-upgrade", self.prefix+"-restore"
        self.containers, self.volumes, self.results = [], [], []
        self.recovery_point = None
        self.cleanup_errors = []
        self.preserved = []

    def state(self, name):
        return docker("inspect", "--type", "container", "--format", "{{.State.Status}} {{.State.ExitCode}}", name,
                      timeout=5).stdout.decode().strip()

    def owner(self, kind, name):
        # Distinguish an absent resource from daemon/permission failures. A
        # name is not proof of ownership, including after a timed-out create.
        label = '{{index .Config.Labels "' + OWNER_LABEL + '"}}'
        args = ["inspect", "--type", "container", "--format", label]
        if kind == "volume":
            args = ["volume", "inspect", "--format", '{{index .Labels "' + OWNER_LABEL + '"}}']
        result = docker(*args, name, check=False, timeout=5)
        if result.returncode == 0:
            return result.stdout.decode().strip()
        error = result.stderr.decode(errors="replace").lower()
        if "no such" in error and name.lower() in error:
            return None
        raise RuntimeError(f"Cannot inspect disposable {kind} {name}: {error}")

    def remove(self, name, kind="container"):
        # Explicit removal after exit avoids some storage-driver auto-remove
        # races. Before each attempt verify our exact ownership label. Never
        # alter or delete an unknown resource, even if its name happens to match.
        args = ("rm", "-f", name) if kind == "container" else ("volume", "rm", name)
        for _ in range(8):
            owner = self.owner(kind, name)
            if owner is None:
                return True
            require(owner == self.token, f"Refusing to remove unowned {kind} {name}.")
            if docker(*args, check=False, timeout=5).returncode == 0:
                return True
            time.sleep(.4)
        return False

    def launch(self, label, image, volume, *, env=(), entry=None, arguments=(), mount=None, detached=False):
        name = self.prefix+"-"+label
        require(self.owner("container", name) is None, f"Container name already exists: {name}.")
        require(self.owner("volume", volume) == self.token, "Refusing to mount an unowned volume.")
        self.containers.append(name)
        command = ["run", "--name", name, "--label", self.label, "--pull", "never", "--network", "none",
                   "--mount", f"type=volume,source={volume},target=/data"]
        if detached:
            command.append("-d")
        if mount:
            command += ["--mount", f"type=bind,source={mount},target=/input.sqlite,readonly"]
        for setting in env:
            command += ["-e", setting]
        if entry:
            command += ["--entrypoint", entry]
        result = docker(*command, image, *arguments, check=False)
        require(self.owner("container", name) == self.token, f"Could not verify container ownership: {name}.")
        return name, result

    def run(self, label, image, volume, *, expect=0, **options):
        name, result = self.launch(label, image, volume, **options)
        state = self.state(name)
        self.results.append(dict(phase=label, cli_exit=result.returncode, actual_exit=state,
                                 stderr=result.stderr.decode(errors="replace")))
        require(result.returncode == expect and state == f"exited {expect}",
                f"{label}: CLI returned {result.returncode}, actual {state}.")
        require(self.remove(name), f"Could not remove disposable container {name}.")
        return result.stdout

    def copy(self, label, volume, name="fixture.sqlite", image=None):
        # Only stopped volumes; no copying a running WAL database.
        data = self.run("copy-"+label, image or self.new, volume, entry="/bin/sh", arguments=(
            "-ec", 'p="/data/$1"; test ! -s "$p-wal"; test "$(stat -c %a "$p")" = 600; cat "$p"', "--", name))
        path = self.directory/(label+".sqlite")
        path.write_bytes(data)
        return path

    def seed(self, label, image, volume, source):
        # Only an invented fixture or its own verified snapshot is mounted.
        source.chmod(0o444)
        try:
            self.run(label, image, volume, entry="/bin/sh", mount=source, arguments=("-ec", '''
                test "$(id -u):$(id -g)" = 10001:10001
                test "$(stat -c "%u:%g %a" /data)" = "10001:10001 700"
                test -z "$(ls -A /data)"
                umask 077
                cat /input.sqlite > /data/fixture.sqlite
                test "$(stat -c %a /data/fixture.sqlite)" = 600
            '''))
        finally:
            source.chmod(0o600)

    def check_api(self, label, image, volume, candidate):
        name, start = self.launch(label, image, volume, detached=True, env=(
            "CONTROL_ROOM_OFFLINE=1", "CONTROL_ROOM_DATABASE=/data/fixture.sqlite", "CONTROL_ROOM_BIND=127.0.0.1:8080"))
        require(start.returncode == 0, f"{label} failed to start.")
        docker("exec", name, "/bin/sh", "-ec", 'test "$(id -u):$(id -g)" = 10001:10001; test "$(stat -c "%u:%g %a" /data)" = "10001:10001 700"')
        deadline = time.monotonic()+30
        last_error = "deadline reached"
        while time.monotonic() < deadline:
            try:
                remaining = deadline-time.monotonic()
                health = request(name, "GET", "/health/ready", timeout=min(3, max(.1, remaining)))
                break
            except Exception as error:
                last_error = str(error)
                if not self.state(name).startswith("running"):
                    raise
                time.sleep(.1)
        else:
            raise RuntimeError(f"{label} readiness failed: {last_error}")
        require(health["status"] == "ok" and health["failing_sources"] == 0, f"{label}: readiness not healthy.")
        if candidate:
            require(health["offline"] and health["durable"] and health["storage"]["readable"]
                    and not health["storage"]["write_enabled"], "Candidate must read persisted data without writing.")
        window = dict(ids=[1], **{"from": START, "to": START+1800})
        catalog = request(name, "GET", "/api/v1/live/data")
        summary = request(name, "POST", "/api/v1/live/data/chart", window)
        page = request(name, "POST", "/api/v1/live/data", dict(window, sort="start", desc=False, export=True))
        expected = [[1, START, START+900, 0.0, 0, START+901], [1, START+900, START+1800, -7.5, 1, START+1801]]
        require(summary["points"] == page["rows"] == expected and summary["covered"] == 1800
                and summary["count"] == 2, f"{label}: stored zero/negative history/export changed.")
        require(any(s["id"] == 1 and s["source"] == "svk" for s in catalog), "SVK source attribution lost.")
        other = request(name, "POST", "/api/v1/live/data/chart", dict(window, ids=[2,3]))
        ids = {s["id"] for s in catalog}
        if candidate:
            require(3 not in ids and all(p[0] != 3 for p in other["points"]), "Pending OPEM exposed.")
            require(other["covered"] == 0 and other["legacy_unverified"] == 900
                    and other["legacy_rows"] == [{"series_id":2,"start_s":START}], "Legacy coverage misreported.")
        else:
            # This tests the old image's original synthetic history/contract,
            # not a grant to re-enable a now-pending source in a real deployment.
            require({2,3} <= ids and other["covered"] == 1800, "Previous image's original history changed.")
        europe = request(name, "GET", "/api/v1/live/europe?zone=SE4&at=2026-12-30T10%3A05%3A00Z")
        border = next(b for b in europe["borders"] if b["id"] == "SE3-SE4")
        flow = border["flow"]
        require(flow["mw"] == 0.0 and flow.get("source") == "svk", "Historical selection lost the genuine zero or source.")
        docker("stop", "-t", "10", name)
        state = self.state(name)
        require(state == "exited 0", f"{label} did not stop gracefully: {state}.")
        require(self.remove(name), f"Could not remove disposable container {name}.")
        self.results.append(dict(phase=label, actual_exit=state, health=health, catalog_ids=sorted(ids),
                                 summary=summary, page=page, other=other, historical_flow=flow))

    def create_volume(self, volume):
        require(self.owner("volume", volume) is None, f"Volume name already exists: {volume}.")
        # Track the planned name so a timeout during creation can be
        # diagnosed, but never clean up without the matching owner label.
        self.volumes.append(volume)
        docker("volume", "create", "--name", volume, "--label", self.label, timeout=10)
        require(self.owner("volume", volume) == self.token, f"Volume ownership not established: {volume}.")

    def migrate(self, label, image, volume):
        migrated_log = self.run(label, image, volume, env=(
            "CONTROL_ROOM_MIGRATE_ONLY=1", "CONTROL_ROOM_DATABASE=/data/fixture.sqlite"))
        log = migrated_log.decode(errors="replace") + self.results[-1]["stderr"]
        require("Database setup/migration complete" in log and "Control Room: http://" not in log,
                "Migration must complete without starting HTTP.")

    def rehearse(self, old_scripts, previous_schema, candidate_schema):
        path = self.directory/"fixture-v4.sqlite"
        fixture(path, old_scripts[:4])
        expected = inspect(path, 4)
        for volume in (self.upgrade, self.restore):
            self.create_volume(volume)
        self.seed("install-previous", self.old, self.upgrade, path)
        # Use the actual previous image to create its own current schema from
        # the same invented v4 fixture; no hand-reconstructed migration ledger.
        if previous_schema > 4:
            self.migrate("previous-migrate", self.old, self.upgrade)
            previous_backup = self.copy("previous-v4-backup", self.upgrade, "fixture.sqlite.v4.bak", image=self.old)
            require(inspect(previous_backup, 4) == expected, "Previous image changed original logical rows.")
        previous_rights = previous_schema >= 5  # v0.10+ fixture contract
        self.check_api("previous-before-upgrade", self.old, self.upgrade, previous_rights)
        before = self.copy("before", self.upgrade, image=self.old)
        require(inspect(before, previous_schema) == expected, "Previous fixture changed logically.")
        if previous_schema >= 6:
            require(cooldown_rows(before) == [], "Previous image invented cooldown state.")
        self.recovery_point = dict(created_at=datetime.now(timezone.utc).isoformat(), schema=previous_schema,
                                   stopped_snapshot_sha256=digest(before))
        if candidate_schema > previous_schema:
            refused = self.run("offline-refusal", self.new, self.upgrade, expect=1, env=(
                "CONTROL_ROOM_OFFLINE=1", "CONTROL_ROOM_DATABASE=/data/fixture.sqlite", "CONTROL_ROOM_BIND=127.0.0.1:0"))
            require(b"offline inspection requires the current schema" in refused
                    or "offline inspection requires the current schema" in self.results[-1]["stderr"], "Wrong refusal reason.")
            require(digest(before) == digest(self.copy("refused", self.upgrade)), "Read-only refusal changed the database.")
            self.migrate("explicit-migrate", self.new, self.upgrade)
            migrated = self.copy("migrated", self.upgrade)
            backup = self.copy("backup", self.upgrade, f"fixture.sqlite.v{previous_schema}.bak")
        else:
            # Same-schema candidate: the stopped pre-upgrade snapshot is the
            # recovery point. Do not expect a migration-generated backup.
            migrated = backup = before
        require(inspect(backup, previous_schema) == inspect(migrated, candidate_schema) == expected,
                "Upgrade/backup changed raw logical rows.")
        if candidate_schema >= 6:
            require(cooldown_rows(migrated) == [], "Migration invented cooldown state.")
        for i in (1,2):
            self.check_api(f"candidate-restart-{i}", self.new, self.upgrade, True)
            require(digest(migrated) == digest(self.copy(f"restart-{i}", self.upgrade)), "Offline restart changed the migrated DB.")
        # Leave upgraded volume intact while restoring into a fresh volume; never
        # run an old binary on a newer schema or the same volume.
        self.seed("restore-previous", self.old, self.restore, backup)
        require(digest(backup) == digest(self.copy("restore-before-start", self.restore, image=self.old)),
                "Restored volume does not contain the exact verified backup bytes.")
        self.check_api("previous-after-restore", self.old, self.restore, previous_rights)
        restored = self.copy("restored", self.restore, image=self.old)
        require(inspect(restored, previous_schema) == expected, "Restored logical history changed.")
        if previous_schema >= 6:
            require(cooldown_rows(restored) == [], "Restored previous cooldown state changed.")
        require(digest(migrated) == digest(self.copy("upgraded-retained", self.upgrade)), "Rollback touched the upgraded volume.")
        if candidate_schema >= 6:
            # Preserve the upgraded/rollback volumes untouched. Each cooldown
            # state gets its own dedicated synthetic copy of the stopped snapshot.
            for state, row in COOLDOWN_STATES:
                label = f"cooldown-{state}"
                volume = f"{self.prefix}-{label}"
                seeded = self.directory/f"fixture-{label}.sqlite"
                cooldown_fixture(migrated, seeded, row)
                require(inspect(seeded, candidate_schema) == expected, "Seeding cooldown changed logical history.")
                self.create_volume(volume)
                self.seed(f"install-{label}", self.new, volume, seeded)
                for i in (1,2):
                    self.check_api(f"{label}-restart-{i}", self.new, volume, True)
                    recovered = self.copy(f"{label}-restart-{i}", volume)
                    require(digest(seeded) == digest(recovered) and cooldown_rows(recovered) == [row]
                            and inspect(recovered, candidate_schema) == expected, "Offline restart changed the persisted cooldown or history.")
                self.results.append(dict(phase=f"{label}-persisted", row=row,
                                         stopped_snapshot_sha256=digest(seeded)))

    def cleanup(self, passed):
        def attempt(kind, name):
            try:
                if not self.remove(name, kind):
                    raise RuntimeError("bounded removal attempts failed")
                return True
            except Exception as error:
                self.cleanup_errors.append(f"{kind} {name}: {error}")
                return False

        clean = True
        for name in self.containers:
            clean = attempt("container", name) and clean
        if passed and clean:
            for volume in self.volumes:
                clean = attempt("volume", volume) and clean
        if not passed or not clean:
            for volume in self.volumes:
                try:
                    if self.owner("volume", volume) == self.token:
                        self.preserved.append(volume)
                except Exception as error:
                    self.cleanup_errors.append(f"volume {volume} inspection: {error}")
                    clean = False
            print("Preserved invented-data volumes for failure diagnosis:", ", ".join(self.preserved))
        return clean


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--previous-image", required=True, help="Pulled previous release amd64 manifest digest")
    parser.add_argument("--previous-revision", required=True, help="Full Git revision of that image")
    parser.add_argument("--candidate-image", required=True, help="Pulled exact candidate amd64 manifest digest")
    parser.add_argument("--candidate-revision", required=True, help="Full Git revision of candidate")
    parser.add_argument("--previous-schema", type=int, choices=(4, 5, 6, 7), default=4,
                        help="Known previous release schema (default: 4, v0.9.0)")
    parser.add_argument("--candidate-schema", type=int, choices=(5, 6, 7), default=5,
                        help="Known candidate schema (default: 5)")
    args = parser.parse_args()
    require(args.previous_schema <= args.candidate_schema, "Do not open a newer schema with an older candidate.")
    os.umask(0o077)
    previous = image_evidence(args.previous_image, args.previous_revision)
    candidate = image_evidence(args.candidate_image, args.candidate_revision)
    require(previous["revision"] != candidate["revision"], "Choose distinct previous and candidate revisions.")
    old_scripts = migrations(previous["revision"], args.previous_schema)
    new_scripts = migrations(candidate["revision"], args.candidate_schema)
    require(new_scripts[:args.previous_schema] == old_scripts, "Previously shipped migration scripts changed.")
    directory = Path(tempfile.mkdtemp(prefix="control-room-upgrade-rehearsal-"))
    print("Invented-data evidence directory:", directory, flush=True)
    test = Rehearsal(args, directory)
    passed = False
    try:
        test.rehearse(old_scripts, args.previous_schema, args.candidate_schema)
        passed = True
    finally:
        try:
            clean = test.cleanup(passed)
        except Exception as error:
            clean = False
            test.cleanup_errors.append(str(error))
        evidence = {"pass": passed and clean, "previous": previous, "candidate": candidate,
                    "previous_schema": args.previous_schema, "candidate_schema": args.candidate_schema,
                    "cleaned": passed and clean, "owned_resource_label": test.label,
                    "volumes": test.volumes, "preserved_volumes": test.preserved,
                    "cleanup_errors": test.cleanup_errors,
                    "recovery_point": test.recovery_point,
                    "sha256": {p.stem:digest(p) for p in sorted(directory.glob("*.sqlite"))},
                    "phases": test.results}
        (directory/"evidence.json").write_text(json.dumps(evidence, indent=2)+"\n")
        require(clean, "Could not remove all disposable containers/volumes; see the evidence directory.")
    print("Pinned-image upgrade, historical read, restart and rollback passed.")


if __name__ == "__main__":
    main()
