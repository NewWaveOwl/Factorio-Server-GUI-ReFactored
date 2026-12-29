"""Black-box checks against the binaries built by Cargo."""
import hashlib
import json
import os
import shutil
import sqlite3
import subprocess
import tempfile
import unittest
import warnings
import zipfile
from contextlib import closing
from pathlib import Path

from fixtures import SECRET, generate, write_json

TARGET = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "debug"
SUFFIX = ".exe" if os.name == "nt" else ""
CLI = TARGET / ("refactored" + SUFFIX)
CHILD = TARGET / "examples" / ("fake_factorio" + SUFFIX)


def link_directory(source, target):
    if os.name == "nt":
        # A junction needs no developer mode or elevation on Windows.
        import _winapi
        _winapi.CreateJunction(str(target), str(source))
    else:
        source.symlink_to(target, target_is_directory=True)


def fingerprint(root):
    def describe(path):
        if path.is_symlink() or path.is_junction():
            return ("link", os.readlink(path))
        if path.is_dir():
            return ("dir",)
        return (path.stat().st_mtime_ns, hashlib.sha256(path.read_bytes()).digest())

    return {path.relative_to(root): describe(path) for path in root.rglob("*")}


class Inspection(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "portable snapshot"
        generate(self.root)
        self.catalog = self.root / "servers/servers.json"
        self.db = self.root / "data/sqlite.db"
        self.save = self.root / "servers/instances/1/saves/A.zip"

    def inspect(self, expected=0, command=(CLI,), timeout=10):
        before = fingerprint(self.root)
        result = subprocess.run(
            [*command, "inspect", "--source", self.root, "--dry-run"],
            capture_output=True, text=True, timeout=timeout,
        )
        self.assertEqual(before, fingerprint(self.root))
        self.assertNotIn(SECRET, result.stdout + result.stderr)
        self.assertEqual(result.returncode, expected, result.stdout + result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual(bool(report["blockers"]), expected != 0)
        return report

    def edit(self, index, **fields):
        catalog = json.loads(self.catalog.read_text(encoding="utf-8"))
        catalog["servers"][index].update(fields)
        write_json(self.catalog, catalog)

    def test_clean_repeatable_and_ignores_unpublished_recovery(self):
        folder = self.save.parent / ".fsm-save-test"
        folder.mkdir()
        (folder / "incomplete.zip").write_bytes(b"unfinished")
        self.edit(0, last_save="Load Latest")
        first = self.inspect()
        self.assertEqual(first, self.inspect())
        self.assertEqual(first["servers"], 2)
        self.assertEqual(first["saves"], 2)
        self.assertEqual(first["database"], {"users": 1, "manifests": 1, "mod_assets": 2})

    def test_documented_cargo_run_inspects_snapshot(self):
        report = self.inspect(command=("cargo", "run", "--locked", "--"), timeout=180)
        self.assertEqual(report, self.inspect())

    def test_conflicts(self):
        self.edit(1, id="1", port=34197, rcon_port=45001)
        problems = [b["problem"] for b in self.inspect(1)["blockers"]]
        for field in ["server ID", "game port", "RCON port"]:
            self.assertTrue(any(field in p for p in problems))

    def test_wrong_instance_save(self):
        self.edit(0, last_save="B.zip")
        self.assertIn("missing selected save", str(self.inspect(1)))

    def test_empty_level_or_broken_zip(self):
        with zipfile.ZipFile(self.save, "w") as archive:
            archive.writestr("world/level.dat", b"")
        self.assertIn("invalid or incomplete save ZIP", str(self.inspect(1)))
        self.save.write_bytes(b"incomplete")
        self.inspect(1)

    def test_bad_json_and_missing_catalog(self):
        self.catalog.write_text('{"version":"' + SECRET + '"}', encoding="utf-8")
        self.inspect(1)
        self.catalog.unlink()
        self.inspect(1)

    def test_missing_asset_and_dangling_membership(self):
        (self.root / "data/mods/example.zip").unlink()
        self.assertIn("missing mod asset", str(self.inspect(1)))
        with closing(sqlite3.connect(self.db)) as db:
            db.execute("UPDATE mod_assets SET deleted_at='removed' WHERE id=1")
            db.commit()
        self.assertIn("unresolved mod manifest", str(self.inspect(1)))

    def test_sidecar_and_missing_database(self):
        journal = self.db.with_name("sqlite.db-wal")
        journal.write_bytes(b"unfinished")
        self.inspect(1)
        journal.unlink()
        self.db.unlink()
        self.inspect(1)

    def test_outside_snapshot(self):
        for escape in ("../outside", "/outside", r"C:\outside", r"..\outside"):
            self.edit(0, paths={"root": escape})
            self.assertIn("unsafe snapshot path", str(self.inspect(1)))

    def test_linked_directory(self):
        source = self.root / "servers/instances/1/mods"
        target = source.rename(source.with_name("other-mods"))
        link_directory(source, target)
        self.assertIn("unsafe snapshot path", str(self.inspect(1)))

    def test_instance_identity_follows_filesystem_case_rules(self):
        catalog = json.loads(self.catalog.read_text(encoding="utf-8"))
        original = catalog["servers"][0]
        instances = self.root / "servers/instances"
        (instances / "1").rename(instances / "A")
        alias = (instances / "a").exists()
        if not alias:
            shutil.copytree(instances / "A", instances / "a")
        for name, port in [("A", 34197), ("a", 34200)]:
            paths = {k: v.replace("instances/1", f"instances/{name}")
                         .replace("backups/1", f"backups/{name}")
                     for k, v in original["paths"].items()}
            row = dict(original, id=name, paths=paths, port=port, rcon_port=port + 10000)
            if name == "A":
                catalog["servers"][0] = row
            else:
                catalog["servers"].append(row)
        write_json(self.catalog, catalog)
        if alias:
            self.assertIn("duplicate physical instance", str(self.inspect(1)))
        else:
            self.assertEqual(self.inspect()["servers"], 3)

    def test_paths_are_owned_by_their_instance_even_when_absent(self):
        first, second = json.loads(self.catalog.read_text(encoding="utf-8"))["servers"]
        for field, value in second["paths"].items():
            if value != first["paths"][field]:
                with self.subTest(field=field):
                    self.edit(0, paths={**first["paths"], field: value})
                    self.inspect(1)
        self.edit(0, paths={**first["paths"], "base_mod_dir": "data/mods"})
        self.inspect(1)
        self.edit(0, paths={**first["paths"], "unknown_file": "data/sqlite.db"})
        self.inspect(1)

    def test_missing_optional_file_under_external_link(self):
        external = self.root.parent / "outside"
        external.mkdir()
        (self.root / "data/backups").mkdir()
        link_directory(self.root / "data/backups/1", external)
        paths = json.loads(self.catalog.read_text(encoding="utf-8"))["servers"][0]["paths"]
        del paths["backups_dir"]  # Only the absent schedule references this junction.
        self.edit(0, paths=paths)
        self.assertIn("unsafe snapshot path", str(self.inspect(1)))

    def test_optional_path_type_and_missing_parent(self):
        self.inspect()
        logs = self.root / "servers/instances/1/logs"
        logs.mkdir()
        (logs / "factorio-current.log").mkdir()
        self.assertIn("wrong catalog path type", str(self.inspect(1)))

    def test_manual_windows_install_requires_matching_configuration(self):
        conf = self.root / "conf.json"
        config = json.loads(conf.read_text(encoding="utf-8"))
        manual = "manual install"
        binary = f"{manual}/bin/x64/factorio.exe"
        (self.root / binary).parent.mkdir(parents=True)
        (self.root / binary).write_bytes(b"placeholder")
        (self.root / manual / "data/base").mkdir(parents=True)
        paths = json.loads(self.catalog.read_text(encoding="utf-8"))["servers"][0]["paths"]
        self.edit(0, paths=dict(paths, version_dir=manual, factorio_binary=binary,
                                base_mod_dir=f"{manual}/data/base"))
        self.inspect(1)
        write_json(conf, dict(config, factorio_dir=manual))
        self.inspect()
        write_json(conf, dict(config, factorio_dir="servers/instances/2"))
        self.inspect(1)

    def test_go_save_formats(self):
        samples = Path(__file__).resolve().parents[2] / "src/factorio_testfiles"
        for name in ("test_1_1.zip", "test_1_1_14.zip"):
            with self.subTest(archive=name):
                shutil.copyfile(samples / name, self.save)
                self.inspect()

    def test_duplicate_level_entries(self):
        for other in ("world/level-init.dat", "other/level-init.dat"):
            with self.subTest(other=other), warnings.catch_warnings():
                warnings.filterwarnings("ignore", message="Duplicate name:")
                with zipfile.ZipFile(self.save, "w") as archive:
                    archive.writestr("world/level-init.dat", b"first")
                    archive.writestr(other, b"second")
                self.inspect(1)
                self.save.write_bytes(self.save.read_bytes().replace(b"first", b"wrong"))
                self.inspect(1)

    def test_numbered_level_segments(self):
        for segment in ("level.dat0", "level.dat12"):
            with self.subTest(segment=segment):
                with zipfile.ZipFile(self.save, "w") as archive:
                    archive.writestr("world/level-init.dat", b"header")
                    archive.writestr(f"world/{segment}", b"segment-data")
                self.inspect()
                self.save.write_bytes(self.save.read_bytes().replace(b"segment-data", b"broken-bytes"))
                self.inspect(1)

    def test_corrupt_level_checksum(self):
        with zipfile.ZipFile(self.save, "w") as archive:
            archive.writestr("world/level-init.dat", b"synthetic-level")
        self.save.write_bytes(self.save.read_bytes().replace(b"synthetic-level", b"corrupted-level"))
        self.assertIn("invalid or incomplete save ZIP", str(self.inspect(1)))

    def test_dry_run_required(self):
        result = subprocess.run([CLI, "inspect", "--source", self.root], capture_output=True)
        self.assertEqual(result.returncode, 2)


class FakeGame(unittest.TestCase):
    def play(self, events, code=0):
        result = subprocess.run([CHILD], input=events, capture_output=True, text=True, timeout=5)
        self.assertEqual(result.returncode, code)
        return result.stdout.splitlines()

    def test_recovery_event_orders(self):
        for events in ("ack\nstart retry.zip\nfinish\n", "start retry.zip\nfinish\nack\n"):
            lines = self.play(events + "quit\n")
            self.assertIn("Loading map", lines[0])
            self.assertIn("Saving game as retry.zip", "\n".join(lines))
            self.assertEqual(lines.index("Saving the map"), 1 if events.startswith("ack") else 3)
            self.assertIn("Saving finished", "\n".join(lines))

    def test_interruption_and_failure(self):
        self.assertIn("Saving game as", self.play("start\ninterrupt\n", 1)[-1])
        self.assertIn("Saving scenario failed", self.play("start\nfail\n")[-1])

    def test_timeout_leaves_child_running_for_late_completion(self):
        with subprocess.Popen([CHILD], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as game:
            try:
                game.stdin.write("start\n")
                game.stdin.flush()
                self.assertIn("Loading map", game.stdout.readline())
                self.assertIn("Saving game as", game.stdout.readline())
                with self.assertRaises(subprocess.TimeoutExpired):
                    game.wait(timeout=0.05)
                output, _ = game.communicate("finish\nquit\n", timeout=5)
                self.assertIn("Saving finished", output)
            finally:
                if game.poll() is None:
                    game.kill()


if __name__ == "__main__":
    unittest.main(verbosity=2)
