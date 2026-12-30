"""Import and discovery must leave both successful and blocked sources unchanged."""
import configparser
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

    def set_mod_target(self, target, *, unpacked=False):
        info = {"name": "example", "version": "1.0.0", "factorio_version": target}
        archive = self.game / "mods/example_1.0.0.zip"
        if unpacked:
            archive.unlink()
            write_json(archive.with_suffix("") / "info.json", info)
        else:
            with zipfile.ZipFile(archive, "w") as mod:
                mod.writestr("example/info.json", json.dumps(info))


class Import(Lab):
    def test_replay_preserves_go_rows_and_login(self):
        with closing(sqlite3.connect(self.db)) as db:
            db.execute("INSERT INTO users SELECT 9,'reader','user',password,NULL FROM users WHERE id=7")
            db.execute("UPDATE server_mod_manifest_items SET to_delete=1 WHERE id=1")
            db.commit()
        receipt = self.migrate()
        self.assertFalse(receipt["activation_enabled"])
        self.assertEqual(receipt["accounts"], {
            "owners": 0, "admins": 1, "viewers": 1, "deleted": 1, "proposed_memberships": 4,
        })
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

    def assert_candidate_blocked(self, target):
        before = fingerprint(target)
        self.invoke("import", "--source", self.src, "--destination", target, expected=1)
        self.invoke("verify-login", "--destination", target, expected=1,
                    stdin=json.dumps({"username": "owner", "password": SECRET}))
        self.assertEqual(before, fingerprint(target))

    def test_windows_asset_paths_are_rebased_only_on_the_copy(self):
        with closing(sqlite3.connect(self.db)) as db:
            db.execute("UPDATE mod_assets SET artifact_path=? WHERE id=1", (r"data\mods\example.zip",))
            db.commit()
        self.migrate()
        with closing(sqlite3.connect(self.copy / "data/sqlite.db")) as db:
            self.assertEqual(db.execute("SELECT artifact_path FROM mod_assets WHERE id=1").fetchone(),
                             ("data/mods/example.zip",))
        with closing(sqlite3.connect(self.db)) as db:
            db.execute("UPDATE mod_assets SET artifact_path=? WHERE id=1", (r"data\..\data\mods\example.zip",))
            db.commit()
        self.dest = self.lab / "unsafe"
        self.migrate(expected=1)

    def test_canonical_destination_and_mixed_roles(self):
        with closing(sqlite3.connect(self.db)) as db:
            for uid, role in [(9, "user"), (10, "viewer"), (11, "owner")]:
                db.execute("INSERT INTO users SELECT ?,?,?,password,NULL FROM users WHERE id=7",
                           (uid, f"test-{uid}", role))
            db.commit()
        receipt = self.migrate()
        self.assertEqual(receipt["accounts"], {
            "owners": 1, "admins": 1, "viewers": 2, "deleted": 1, "proposed_memberships": 8,
        })
        # A different spelling of the same physical destination must still work.
        alias = self.lab / "source" / ".." / self.dest.name
        self.assertEqual(receipt, self.invoke("import", "--source", self.src, "--destination", alias))
        self.invoke("verify-login", "--destination", alias,
                    stdin=json.dumps({"username": "owner", "password": SECRET}))

    def test_reject_copied_candidate_with_absolute_ini(self):
        (self.game / "config/config.ini").write_text("[path]\nwrite-data=/old\n")
        receipt = self.migrate()
        copied = self.lab / "copied"
        shutil.copytree(self.dest, copied)
        self.assert_candidate_blocked(copied)
        self.assertEqual(receipt, self.migrate())

    def test_reject_moved_candidate_without_ini(self):
        receipt = self.migrate()
        moved = self.dest.rename(self.lab / "moved")
        self.assert_candidate_blocked(moved)
        moved.rename(self.dest)
        self.assertEqual(receipt, self.migrate())

    def test_recheck_receipt_accounts_against_database(self):
        receipt = self.migrate()
        path = self.dest / "ready/receipt.json"
        for change in [{"owners": 1, "admins": 0}, {"viewers": 1}, {"deleted": 0},
                       {"proposed_memberships": 0}]:
            with self.subTest(change=change):
                write_json(path, dict(receipt, accounts=dict(receipt["accounts"], **change)))
                self.assert_candidate_blocked(self.dest)
        write_json(path, receipt)
        self.assertEqual(receipt, self.migrate())

    def test_manifest_requires_to_delete_even_when_empty(self):
        with closing(sqlite3.connect(self.db)) as db:
            db.execute("DELETE FROM server_mod_manifest_items")
            db.execute("ALTER TABLE server_mod_manifest_items DROP COLUMN to_delete")
            db.commit()
        self.assertIn("database", self.migrate(1))
        self.assertFalse((self.dest / "ready").exists())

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

    def test_load_latest_replay_checks_both_trees(self):
        catalog = json.loads(self.catalog.read_text())
        catalog["servers"][1]["last_save"] = "Load Latest"
        write_json(self.catalog, catalog)
        saves = self.game / "saves"
        shutil.copyfile(self.src / "servers/instances/1/saves/A.zip", saves / "older.ZIP")
        # Use times in the same second so whole-second fingerprints would miss the switch.
        t = 1704067200 * 10**9
        os.utime(saves / "older.ZIP", ns=(t, t))
        os.utime(saves / "B.zip", ns=(t, t + 1000000))
        receipt = self.migrate()
        for tree in (self.src, self.copy):
            with self.subTest(tree=tree.name):
                older = tree / "servers/instances/2/saves/older.ZIP"
                os.utime(older, ns=(t, t + 2000000))
                self.assertIn("destination", self.migrate(1))
                os.utime(older, ns=(t, t))
                self.assertEqual(receipt, self.migrate())

    def test_admin_path_is_rebased_and_optional(self):
        config = self.src / "conf.json"
        conf = json.loads(config.read_text())
        invalid_paths = ["../outside.json", str(self.lab / "outside.json"), "data/../admins.json"]
        for i, invalid in enumerate(invalid_paths):
            with self.subTest(path=invalid):
                write_json(config, dict(conf, factorio_admin_file=invalid))
                self.dest = self.lab / f"invalid-{i}"
                self.migrate(1)
                self.assertFalse((self.dest / "ready").exists())
        valid = "data/config/optional-admins.json"
        write_json(config, dict(conf, factorio_admin_file=valid))
        self.dest = self.lab / "candidate"
        self.migrate()
        self.assertEqual(json.loads((self.copy / "conf.json").read_text())["factorio_admin_file"], valid)

    def test_ini_preserves_sections(self):
        ini = self.game / "config/config.ini"
        ini.write_bytes(b"[general]\r\nlocale=en\r\nread-data=other-section\r\n"
                        b"[path]\r\n; keep this\r\nread-data = /old\r\ncustom=path-only\r\n"
                        b"[other]\r\nwrite-data=unchanged\r\n")
        self.migrate()
        data = (self.copy / ini.relative_to(self.src)).read_bytes()
        config = configparser.ConfigParser()
        config.read_string(data.decode())
        self.assertEqual(config.sections(), ["general", "path", "other"])
        self.assertEqual(config["path"]["custom"], "path-only")
        self.assertIn(b"; keep this\r\n", data)
        self.assertNotIn("custom", config["general"])
        self.assertEqual(config["general"]["read-data"], "other-section")
        self.assertNotEqual(config["path"]["read-data"], "/old")
        self.assertIn("write-data", config["path"])
        self.assertEqual(config["other"]["write-data"], "unchanged")

    def test_missing_ini_path_section(self):
        ini = self.game / "config/config.ini"
        ini.write_text("[general]\nlocale=en")
        self.migrate()
        config = configparser.ConfigParser()
        config.read(self.copy / ini.relative_to(self.src))
        self.assertIn("write-data", config["path"])
        self.assertEqual(config["general"]["locale"], "en")

    def test_recover_missing_or_empty_intent(self):
        for name in ("missing", "empty"):
            with self.subTest(name=name):
                self.dest = self.lab / name
                self.dest.mkdir()
                if name == "empty":
                    (self.dest / "intent").touch()
                receipt = self.migrate()
                self.assertEqual((self.dest / "intent").read_text(), receipt["source"])
                self.assertEqual(self.migrate(), receipt)

    def test_never_adopt_unrelated_or_published_output(self):
        for name in ("foreign", "ready"):
            with self.subTest(name=name):
                self.dest = self.lab / name
                self.dest.mkdir()
                (self.dest / name).mkdir()
                if name == "ready":
                    (self.dest / "intent").touch()
                before = fingerprint(self.dest)
                self.migrate(1)
                self.assertEqual(before, fingerprint(self.dest))

    def test_nonempty_invalid_intent_is_untouched(self):
        self.dest.mkdir()
        (self.dest / "intent").write_bytes(b"different source")
        before = fingerprint(self.dest)
        self.migrate(1)
        self.assertEqual(before, fingerprint(self.dest))

    def test_disabled_mod_does_not_constrain_game_version(self):
        self.set_mod_target("3.0")
        write_json(self.game / "mods/mod-list.json", {"mods": [
            {"name": "base", "enabled": True},
            {"name": "example", "enabled": False},
        ]})
        self.migrate()

    def test_check_enabled_mod_game_version(self):
        self.set_mod_target("3.0")
        self.assertIn("Factorio version", self.migrate(1))
        self.assertFalse((self.dest / "ready").exists())
        self.set_mod_target("2.1")
        self.dest = self.lab / "compatible"
        self.migrate()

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

    def test_incompatible_unpacked_mod_leaves_stale_catalog(self):
        info = self.discover()
        self.set_mod_target("2.0", unpacked=True)
        self.assertIn("Factorio version", self.discover(expected=1))
        self.assertEqual(self.current(info)["state"], "stale")
        self.assertEqual(self.discover("1")["enabled_mods"], 1)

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
