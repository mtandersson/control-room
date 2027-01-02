#!/usr/bin/env python3
"""Local safety tests for the pinned-image rehearsal, without Docker resources."""

import argparse
from contextlib import closing
import importlib.util
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("rehearsal", Path(__file__).with_name("release-upgrade-rehearsal.py"))
rehearsal = importlib.util.module_from_spec(spec)
spec.loader.exec_module(rehearsal)


def result(code=0, stdout=b"", stderr=b""):
    return subprocess.CompletedProcess([], code, stdout, stderr)


class Safety(unittest.TestCase):
    def setUp(self):
        args = argparse.Namespace(previous_image="old", candidate_image="new")
        self.test = rehearsal.Rehearsal(args, Path("/unused"))

    def test_explicit_missing_is_not_a_daemon_error(self):
        with patch.object(rehearsal, "docker", return_value=result(1, stderr=b"Error: No such volume: intended")):
            self.assertIsNone(self.test.owner("volume", "intended"))
        with patch.object(rehearsal, "docker", return_value=result(1, stderr=b"Cannot connect to Docker daemon")):
            with self.assertRaises(RuntimeError):
                self.test.owner("volume", "intended")

    def test_collision_never_removed(self):
        for kind in ("volume", "container"):
            with patch.object(self.test, "owner", return_value="different-owner"), patch.object(rehearsal, "docker") as docker:
                with self.assertRaisesRegex(RuntimeError, "unowned"):
                    self.test.remove("name", kind)
                docker.assert_not_called()

    def test_existing_name_or_unowned_volume_never_launched(self):
        for ownership in (["existing-owner"], [None, "different-owner"]):
            with patch.object(self.test, "owner", side_effect=ownership), patch.object(rehearsal, "docker") as docker:
                with self.assertRaises(RuntimeError):
                    self.test.launch("probe", "pinned", "volume")
                docker.assert_not_called()

    def test_launch_is_labelled_and_no_pull_or_network(self):
        with patch.object(self.test, "owner", side_effect=[None, self.test.token, self.test.token]), \
             patch.object(rehearsal, "docker", return_value=result()) as docker:
            name, _ = self.test.launch("probe", "pinned", "volume")
            args = docker.call_args.args
            self.assertIn(name, args)
            self.assertIn(self.test.label, args)
            self.assertEqual(args[args.index("--pull")+1], "never")
            self.assertEqual(args[args.index("--network")+1], "none")

    def test_removal_rechecks_label_after_failed_attempt(self):
        with patch.object(self.test, "owner", side_effect=[self.test.token, "other"]), \
             patch.object(rehearsal, "docker", return_value=result(1)) as docker, patch.object(rehearsal.time, "sleep"):
            with self.assertRaisesRegex(RuntimeError, "unowned"):
                self.test.remove("name")
            docker.assert_called_once_with("rm", "-f", "name", check=False, timeout=5)

    def test_cleanup_timeout_records_failure_and_preserves_owned_volume(self):
        self.test.containers = ["attempted-container"]
        self.test.volumes = ["attempted-volume"]
        with patch.object(self.test, "remove", side_effect=subprocess.TimeoutExpired("docker", 5)), \
             patch.object(self.test, "owner", return_value=self.test.token):
            self.assertFalse(self.test.cleanup(True))
        self.assertIn("attempted-container", self.test.cleanup_errors[0])
        self.assertEqual(self.test.preserved, ["attempted-volume"])


class CooldownFixture(unittest.TestCase):
    def test_separate_cooldown_copy_preserves_history_and_never_overwrites(self):
        self.check_version(6)

    def test_schema_seven_keeps_cooldown_and_requires_explorer_indexes(self):
        self.check_version(7)

    def check_version(self, version):
        # Exercise the actual shipped migrations, not a duplicated table DDL.
        paths = sorted((rehearsal.ROOT/"src/migrations").glob("*.sql"))
        scripts = [p.read_text() for p in paths[:version]]
        self.assertEqual(len(scripts), version)
        with tempfile.TemporaryDirectory() as work:
            source = Path(work)/"source.sqlite"
            rehearsal.fixture(source, scripts[:4])
            expected = rehearsal.inspect(source, 4)
            with closing(sqlite3.connect(source)) as db:
                for migration in scripts[4:]:
                    db.executescript(migration)
                with db:
                    db.execute(f"PRAGMA user_version={version}")
                    db.executemany("INSERT INTO schema_migrations VALUES(?,?,?)",
                                   [(v, rehearsal.START, "fixture") for v in range(5,version+1)])
            self.assertEqual(rehearsal.inspect(source, version), expected)
            self.assertEqual(rehearsal.cooldown_rows(source), [])
            before = rehearsal.digest(source)
            for state, row in rehearsal.COOLDOWN_STATES:
                with self.subTest(state=state):
                    seeded = Path(work)/f"seeded-{state}.sqlite"
                    rehearsal.cooldown_fixture(source, seeded, row)
                    self.assertEqual(rehearsal.digest(source), before)
                    self.assertEqual(rehearsal.inspect(seeded, version), expected)
                    self.assertEqual(rehearsal.cooldown_rows(seeded), [row])
                    seeded_before = rehearsal.digest(seeded)
                    with self.assertRaisesRegex(RuntimeError, "new stopped synthetic copy"):
                        rehearsal.cooldown_fixture(source, seeded, row)
                    self.assertEqual(rehearsal.digest(seeded), seeded_before)
                    another = Path(work)/f"another-{state}.sqlite"
                    with self.assertRaisesRegex(RuntimeError, "initially empty"):
                        rehearsal.cooldown_fixture(seeded, another, row)
                    self.assertFalse(another.exists())
                    self.assertEqual(rehearsal.digest(source), before)
                    self.assertEqual(rehearsal.digest(seeded), seeded_before)
            invalid = Path(work)/"invalid.sqlite"
            with self.assertRaisesRegex(RuntimeError, "known invented cooldown"):
                rehearsal.cooldown_fixture(source, invalid, ("other.invalid", 1, 0, 0))
            self.assertFalse(invalid.exists())


if __name__ == "__main__":
    unittest.main()
