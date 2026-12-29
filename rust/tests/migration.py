"""Import and discovery must leave both successful and blocked sources unchanged."""
import json
import os
import shutil
import sqlite3
import subprocess
import tempfile
import unittest
import zipfile
from contextlib import closing
from pathlib import Path

from compatibility import CLI, TARGET, SUFFIX, fingerprint, link_directory
from fixtures import SECRET, generate, write_json


class Lab(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.lab = Path(temp.name)
        self.src = self.lab / "source"
        self.dest = self.lab / "candidate"
        self.copy = self.dest / "ready/snapshot"
        self.db = self.src / "data/sqlite.db"
        self.catalog = self.src / "servers/servers.json"
        self.game = self.src / "servers/instances/2"
        generate(self.src)

    def invoke(self, *args, expected=0, stdin=None):
        before = fingerprint(self.src)
        result = subprocess.run([CLI, *args], input=stdin, text=True, timeout=30, capture_output=True)
        self.assertEqual(fingerprint(self.src), before)
        self.assertNotIn(SECRET, result.stdout + result.stderr)
        self.assertNotIn(str(self.lab), result.stdout + result.stderr)
        self.assertEqual(result.returncode, expected, result.stderr)
        return json.loads(result.stdout) if not expected else result.stderr

    def migrate(self, expected=0):
        return self.invoke("import", "--source", self.src, "--destination", self.dest, expected=expected)


class Import(Lab):
    def test_replay_preserves_go_rows_and_login(self):
        with closing(sqlite3.connect(self.db)) as db:
            db.execute("INSERT INTO users SELECT 9,'reader','user',password,NULL FROM users WHERE id=7")
            db.commit()
        receipt = self.migrate()
        self.assertFalse(receipt["activation_enabled"])
        self.assertEqual(receipt["accounts"]["deleted"], 1)
        before = fingerprint(self.dest)
        self.assertEqual(self.migrate(), receipt)
        with closing(sqlite3.connect(self.db)) as original, closing(sqlite3.connect(self.copy / "data/sqlite.db")) as staged:
            for table in ["users", "mod_assets", "mod_presets", "mod_preset_items",
                          "server_mod_manifests", "server_mod_manifest_items"]:
                sql = f"SELECT * FROM {table} ORDER BY id"
                self.assertEqual(original.execute(sql).fetchall(), staged.execute(sql).fetchall())
            self.assertEqual(staged.execute("SELECT * FROM import_history").fetchall(),
                             [(1, receipt["source"], 0, 0)])
            self.assertEqual(staged.execute("SELECT * FROM proposed_memberships ORDER BY 1,2").fetchall(),
                             [(7, "1", "admin"), (7, "2", "admin"), (9, "1", "viewer"), (9, "2", "viewer")])
        for user, password, code in [("owner", SECRET, 0), ("owner", "wrong", 1), ("removed", SECRET, 1)]:
            self.invoke("verify-login", "--destination", self.dest, expected=code,
                        stdin=json.dumps({"username": user, "password": password}))
        self.assertEqual(before, fingerprint(self.dest))

    def test_rehearsal_isolation(self):
        catalog = json.loads(self.catalog.read_text())
        catalog["servers"][1].update(autostart=True, watchdog_interval=15, pending_restart=True,
                                     memory_mib=4096, bind_ip="0.0.0.0", extra={"unknown": 44})
        write_json(self.catalog, catalog)
        write_json(self.src / "data/vpn-access.json", {"mode": "everyone", "adapter": "test"})
        write_json(self.src / "data/backups/2/backup-schedule.json", {"enabled": True, "retention": 8})
        ini = self.game / "config/config.ini"
        ini.write_text("[path]\nwrite-data = /old\n[other]\nfuture=42\n")
        save = self.game / "saves/B.zip"
        os.utime(save, (1704067200, 1704067200))
        self.migrate()
        self.assertEqual((self.copy / save.relative_to(self.src)).stat().st_mtime_ns, save.stat().st_mtime_ns)

        def read(name):
            return json.loads((self.copy / name).read_text())
        conf = read("conf.json")
        self.assertNotIn("cookie_encryption_key", conf)
        self.assertEqual(conf["server_ip"], "127.0.0.1")
        self.assertEqual(read("data/vpn-access.json")["mode"], "private")
        self.assertEqual(read("data/backups/2/backup-schedule.json"), {"enabled": False, "retention": 8})
        after = read("servers/servers.json")
        self.assertEqual(after["next_id"], 3)
        server = after["servers"][1]
        for field in ("id", "version", "extra", "pending_restart", "memory_mib", "last_save", "paths"):
            self.assertEqual(server[field], catalog["servers"][1][field])
        self.assertFalse(server["autostart"])
        self.assertEqual(server["watchdog_interval"], 0)
        self.assertNotIn("rcon_pass", server)
        self.assertEqual(server["bind_ip"], "127.0.0.1")
        self.assertTrue(read("rehearsal-intent.json")["servers"]["2"]["autostart"])
        ports = [s[k] for s in after["servers"] for k in ("port", "rcon_port")] + [int(conf["server_port"])]
        self.assertEqual(len(set(ports)), 5)
        self.assertFalse(set(ports) & {34197, 34198, 45001, 45002})
        settings = read(server["paths"]["settings_file"])
        self.assertEqual(settings["game_password"], SECRET)
        self.assertFalse(settings["visibility"]["public"])
        config = (self.copy / ini.relative_to(self.src)).read_text()
        self.assertNotIn("/old", config)
        self.assertIn("future=42", config)
        for name in ["servers/instances/2/saves/B.zip", "data/mods/example.zip"]:
            self.assertEqual((self.copy / name).read_bytes(), (self.src / name).read_bytes())

    def test_reject_modified_candidate_or_source(self):
        self.migrate()
        copied = self.copy / "servers/instances/2/saves/B.zip"
        copied.write_bytes(b"new progress")
        self.migrate(1)
        self.assertEqual(copied.read_bytes(), b"new progress")
        (self.src / "unexpected").touch()
        self.assertIn("destination", self.migrate(1))

    def test_replay_interrupted_stage(self):
        self.migrate()
        partial = self.dest / ".pending-interrupted"
        (self.dest / "ready").rename(partial)
        (partial / "snapshot/data/sqlite.db").write_bytes(b"partial")
        self.migrate()
        self.assertTrue((self.copy / "data/sqlite.db").is_file())
        self.assertEqual((partial / "snapshot/data/sqlite.db").read_bytes(), b"partial")

    def test_unmapped_role_rolls_back(self):
        with closing(sqlite3.connect(self.db)) as db:
            db.execute("UPDATE users SET role='unknown'")
            db.commit()
        self.assertIn("role", self.migrate(1))
        self.assertFalse((self.dest / "ready").exists())

    def test_local_bootstrap_password_file_blocks_publication(self):
        (self.src / "data/admin-credentials.txt").write_text(SECRET)
        self.migrate(1)
        self.assertFalse((self.dest / "ready").exists())

    def test_missing_admin_and_invalid_hash(self):
        for column, value in [("password", "invalid"), ("role", "viewer")]:
            with closing(sqlite3.connect(self.db)) as db:
                previous = db.execute(f"SELECT {column} FROM users WHERE id=7").fetchone()[0]
                db.execute(f"UPDATE users SET {column}=? WHERE id=7", (value,))
                db.commit()
                self.dest = self.lab / column
                self.migrate(1)
                self.assertFalse((self.dest / "ready").exists())
                db.execute(f"UPDATE users SET {column}=? WHERE id=7", (previous,))
                db.commit()

    def test_broken_preset(self):
        with closing(sqlite3.connect(self.db)) as db:
            db.execute("UPDATE mod_preset_items SET mod_asset_id=999")
            db.commit()
        self.migrate(1)
        self.assertFalse((self.dest / "ready").exists())

    def test_missing_dependency(self):
        with zipfile.ZipFile(self.game / "mods/example_1.0.0.zip", "w") as archive:
            archive.writestr("example/info.json", json.dumps({"name": "example", "version": "1.0.0",
                                                               "dependencies": ["missing >= 1.2"]}))
        self.assertIn("dependency", self.migrate(1))

    def test_nested_output_and_unlisted_links(self):
        self.invoke("import", "--source", self.src, "--destination", self.src / "nested", expected=1)
        outside = self.lab / "other"
        outside.mkdir()
        link_directory(self.src / "alias", outside)
        self.migrate(1)
        self.assertFalse(self.dest.exists())


class Discovery(Lab):
    def setUp(self):
        super().setUp()
        exe = "factorio" + SUFFIX
        self.binary = self.src / "servers/versions/2.1.28/bin/x64" / exe
        shutil.copy2(TARGET / "examples" / ("fake_discovery" + SUFFIX), self.binary)
        catalog = json.loads(self.catalog.read_text())
        for server in catalog["servers"]:
            server["paths"]["factorio_binary"] = self.binary.relative_to(self.src).as_posix()
        write_json(self.catalog, catalog)
        self.cache = self.lab / "cache"

    def discover(self, server="2", expected=0):
        return self.invoke("discover", "--source", self.src, "--server", server,
                           "--cache", self.cache, "--trust-game", expected=expected)

    def current(self, info):
        return json.loads((self.cache / info["slot"] / "current.json").read_text())

    def test_configuration_invalidation_and_isolation(self):
        one = self.discover("1")
        two = self.discover()
        previous = self.current(one)
        self.assertEqual((one["prototypes"], two["prototypes"]), (1, 2))
        self.assertEqual(two["fingerprint"], self.discover()["fingerprint"])
        settings = self.game / "mods/mod-settings.dat"
        settings.write_bytes(b"on")
        changed = self.discover()
        self.assertNotEqual(changed["fingerprint"], two["fingerprint"])
        index = self.current(changed)
        self.assertFalse(index["runtime_available"])
        self.assertEqual(index["mods"]["example"], "1.0.0")
        path = self.cache / changed["slot"] / index["directory"] / "data-raw-dump.json"
        resource = json.loads(path.read_text())["resource"]["example"]
        self.assertTrue(resource["unknown"]["flag"])
        self.assertEqual(resource["startup"], list(b"on"))
        write_json(self.game / "mods/mod-list.json", {"mods": [{"name":"base", "enabled":True}]})
        switched = self.discover()
        self.assertEqual(switched["prototypes"], 1)
        self.assertNotEqual(switched["fingerprint"], changed["fingerprint"])
        self.assertEqual(previous, self.current(one))
        settings.write_bytes(b"fail")
        self.discover(expected=1)
        self.assertEqual(self.current(two), {"state":"stale", "writes_enabled":False})
        self.assertEqual(previous, self.current(one))

    def test_trust_required_and_failed_executable(self):
        self.invoke("discover", "--source", self.src, "--server", "2",
                    "--cache", self.cache, expected=2)
        self.assertFalse(self.cache.exists())
        info = self.discover()
        self.binary.write_bytes(b"not an executable")
        self.discover(expected=1)
        self.assertEqual(self.current(info)["state"], "stale")


if __name__ == "__main__":
    unittest.main(verbosity=2)
