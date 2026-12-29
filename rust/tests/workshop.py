"""Black-box M5 tests using two disposable games and no portal account."""
import hashlib
import io
import json
import shutil
import tarfile
import tempfile
import unittest
import zipfile
import zlib
from pathlib import Path

from fixtures import generate, write_json, SECRET
from workshop_client import Client, MANAGER


def package(entries):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w", zipfile.ZIP_DEFLATED) as z:
        for path, contents in entries.items():
            z.writestr(path, contents)
    return data.getvalue()


def mod(name, version="1.0.0", dependencies=(), series="2.1"):
    info = dict(name=name, version=version, dependencies=dependencies, factorio_version=series)
    return package({f"{name}_{version}/info.json": json.dumps(info)})


def snapshot(path):
    return {p.relative_to(path): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in path.rglob("*") if p.is_file() and p.name != 'workshop.lock'}


def fixture(source):
    generate(source)
    exe = MANAGER.parent / "examples" / ("fake_discovery" + MANAGER.suffix)
    binary = source / "servers/versions/2.1.28/bin/x64/factorio"
    shutil.copy2(exe, binary)
    (source / "servers/instances/1/config/config.ini").write_text("[other]\nkeep=1\n[path]\n")


class Workshop(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        source = root / "source"
        fixture(source)
        baseline = snapshot(source)
        self.addCleanup(lambda: self.assertEqual(snapshot(source), baseline))
        self.lab = root / "workshop"
        self.c = Client(self.lab, source)
        self.addCleanup(lambda: self.c.stop())
        self.servers = self.lab / "snapshot/servers"
        self.first = self.servers / "instances/1"
        self.other = self.servers / "instances/2"
        self.cmd = self.c.command

    def upload(self, data, kind="mod", expected=200):
        rev = self.c.view()["revision"]
        return self.c.request(f"/api/upload/1/{rev}/{kind}", data, expected)

    def test_read_only_and_authorization(self):
        before = snapshot(self.lab)
        self.assertEqual(self.c.request("/api/servers"), ["1", "2"])
        self.c.request("/api/servers/1", token=False, expected=401)
        self.c.request("/api/command", {"action": "clear"}, token=False, expected=401)
        self.c.request("/api/servers/3", expected=400)
        self.c.request("/api/servers/1", b"", expected=405)
        self.assertIsNone(self.c.view()["desired"])
        self.assertFalse(self.c.view()["preview"]["can_apply"])
        self.assertIn("example preset", self.c.view()["presets"])
        self.assertTrue(self.c.view("2")["desired"]["mods"]["example"]["enabled"])
        summary = self.c.request("/api/summary/2")
        self.assertEqual(set(summary), {"server", "mods", "version"})
        self.assertNotIn(SECRET, str(self.c.view()))
        self.assertEqual(snapshot(self.lab), before)

    def test_viewer_token_is_scoped_and_revocable(self):
        admin = self.c.token
        self.c.token = self.cmd("viewer_token")["token"]
        self.assertEqual(self.c.request("/api/summary/1")["server"], "1")
        self.c.request("/api/summary/2", expected=401)
        self.c.request("/api/servers/1", expected=401)
        self.c.request("/api/command", {"action": "apply", "server": "1"}, expected=401)
        viewer, self.c.token = self.c.token, admin
        self.cmd("revoke_viewer")
        self.c.token = viewer
        self.c.request("/api/summary/1", expected=401)

    def test_preview_dependencies_and_isolation(self):
        other = snapshot(self.other)
        self.upload(mod("factory", dependencies=["tool >= 1.0.0", "? absent", "! obsolete"]))
        self.cmd("pin", name="factory", version="1.0.0")
        self.assertFalse(self.c.view()["preview"]["can_apply"])
        before = snapshot(self.first)
        self.cmd("apply", expected=400)
        self.cmd("resolve", expected=400)
        self.assertEqual(snapshot(self.first), before)
        self.upload(mod("tool", "1.1.0", series="3.0"))
        self.upload(mod("tool"))
        self.cmd("resolve")
        self.assertEqual(self.c.view()["desired"]["mods"]["tool"]["version"], "1.0.0")
        self.assertEqual(self.cmd("apply")["catalog"]["enabled_mods"], 3)
        self.assertEqual(self.c.view()["generation"], 1)
        self.cmd("toggle", name="tool", value=False)
        self.cmd("apply", expected=400)
        self.cmd("remove", name="factory")
        self.assertEqual(self.cmd("apply")["catalog"]["enabled_mods"], 1)
        self.cmd("delete_asset", name="factory@1.0.0", expected=400)
        self.assertEqual(self.cmd("rollback")["catalog"]["enabled_mods"], 3)
        self.assertEqual(snapshot(self.other), other)
        self.assertIsNone(self.c.view("2")["catalog"])

    def test_lease_revision_and_library(self):
        self.cmd("reset")
        self.cmd("clear", revision=0, expected=400)
        marker = self.first / ".runtime-owner"
        marker.write_text("foreign")
        self.assertFalse(self.c.view()["preview"]["can_apply"])
        self.cmd("apply", expected=400)
        self.assertEqual(marker.read_text(), "foreign")
        self.cmd("delete_asset", name="example@1.0.0", expected=400)
        self.upload(mod("unused"))
        self.cmd("delete_asset", name="unused@1.0.0")
        self.assertNotIn("unused@1.0.0", self.c.view()["library"])

    def test_interruption(self):
        self.cmd("pin", name="example", version="1.0.0")
        self.c.stop()
        # State immediately after swapping mods, before committing discovery.
        before = snapshot(self.first)
        tx = self.lab / "transactions/abc"
        tx.mkdir()
        shutil.copyfile(self.servers / "servers.json", tx / "servers.json")
        shutil.copyfile(self.first / "config/config.ini", tx / "config.ini")
        write_json(self.lab / "pending.json", dict(id="1", transaction="abc", generation=0))
        (tx / "lease").write_text("lease")
        (self.first / ".runtime-owner").hardlink_to(tx / "lease")
        (self.first / "mods").rename(tx / "old")
        write_json(self.first / "mods/mod-list.json", {"mods": []})
        (self.first / "config/config.ini").write_text("bad")
        self.c = Client(self.lab)
        self.assertEqual(snapshot(self.first), before)
        self.assertFalse((self.lab / "pending.json").exists())
        self.assertEqual(self.c.command("apply")["catalog"]["enabled_mods"], 2)

    def test_pack_share_revocation(self):
        self.cmd("save_pack", "2", name="demo")
        self.cmd("load_pack", name="demo")
        self.assertTrue(self.c.view()["desired"]["mods"]["example"]["enabled"])
        self.cmd("share", name="demo")
        path = "/share/" + self.c.view()["shares"]["demo"]
        archive = self.c.request(path, token=False, raw=True)
        with zipfile.ZipFile(io.BytesIO(archive)) as z:
            self.assertIn("example_1.0.0.zip", z.namelist())
            self.assertNotIn("servers.json", z.namelist())
        self.cmd("revoke", name="demo")
        self.c.request(path, token=False, expected=404)
        self.cmd("save_preset", name="test")
        self.cmd("clear")
        self.cmd("load_preset", name="test")
        self.assertIn("example", self.c.view()["desired"]["mods"])

    def test_versions(self):
        self.cmd("uninstall", version="2.1.28", expected=400)
        self.cmd("pin", name="example", version="1.0.0")
        self.cmd("reset")
        entries = {"factorio/data/base/info.json": '{"name":"base","version":"2.1.29"}',
                   "factorio/bin/x64/factorio": b"not executable"}
        self.upload(package(entries), "2.1.29")
        self.cmd("install", version="2.1.29")
        self.cmd("select_version", version="2.1.29", channel="experimental")
        self.cmd("uninstall", version="2.1.29", expected=400)
        before = snapshot(self.first)
        self.cmd("apply", expected=400)
        self.assertEqual(snapshot(self.first), before)
        self.assertEqual(self.c.view()["installed"]["version"], "2.1.28")
        self.cmd("reset")
        self.cmd("uninstall", version="2.1.29")
        self.cmd("clear_download", version="2.1.29")
        self.assertNotIn("2.1.29", self.c.view()["versions"])
        self.assertEqual(self.c.view()["downloads"], [])

    def test_successful_switch_and_rollback(self):
        binary = self.servers / "versions/2.1.28/bin/x64/factorio"
        distribution = package({
            "factorio/data/base/info.json": '{"name":"base","version":"2.1.29"}',
            "factorio/version.fixture": "2.1.29",
            "factorio/bin/x64/factorio": binary.read_bytes()})
        self.upload(distribution, "2.1.29")
        self.cmd("install", version="2.1.29")
        self.cmd("select_version", version="2.1.29", channel="experimental")
        self.cmd("apply")
        self.assertEqual(self.c.view()["installed"]["version"], "2.1.29")
        self.assertEqual(self.c.view("2")["installed"]["version"], "2.1.28")
        self.assertIn("2.1.29", (self.first / "config/config.ini").read_text())
        self.cmd("uninstall", version="2.1.28", expected=400)
        self.cmd("rollback")
        self.assertEqual(self.c.view()["installed"]["version"], "2.1.28")
        self.assertIn("2.1.28", (self.first / "config/config.ini").read_text())

    def test_settings_scope_bounds_and_round_trip(self):
        self.cmd("reset")
        self.cmd("apply")
        self.cmd("setting", name="limit", scope="runtime-global", value=2, expected=400)
        self.cmd("setting", name="limit", scope="startup", value=9, expected=400)
        self.cmd("setting", name="limit", scope="startup", value=2)
        self.cmd("setting", name="alerts", scope="runtime-global", value=False)
        self.cmd("apply")
        rows = {r["declaration"]["name"]: r["value"] for r in self.cmd("settings")}
        self.assertEqual(rows, {"limit": 2, "alerts": False})
        self.cmd("rollback")
        self.assertFalse((self.first / "mods/mod-settings.dat").exists())

    def test_tar_and_traversal(self):
        self.upload(package({"game/../../bad": b"oops"}), "2.1.29")
        self.cmd("install", version="2.1.29", expected=400)
        self.upload(package({"../info.json": b"{}"}), expected=400)
        self.upload(b"truncated", "settings", expected=400)
        data = io.BytesIO()
        with tarfile.open(fileobj=data, mode="w:xz") as archive:
            link = tarfile.TarInfo("factorio/bin/x64/factorio")
            link.type = tarfile.SYMTYPE
            link.linkname = "../../../elsewhere"
            archive.addfile(link)
        self.upload(data.getvalue(), "2.1.29")
        self.cmd("install", version="2.1.29", expected=400)
        self.assertFalse((self.servers / "bad").exists())

    def test_conflict_and_cycle(self):
        for name, deps in [("one", ["two"]), ("two", ["one"]), ("no", ["! base"])]:
            self.upload(mod(name, dependencies=deps))
            self.cmd("pin", name=name, version="1.0.0")
        issues = self.c.view()["preview"]["issues"]
        self.assertIn("dependency cycle", issues)
        self.assertTrue(any("! base" in err for err in issues))

    def test_save_reconstruction_with_custom_scenario(self):
        header = (b"\x02\0\x01\0\x1c\0\x04\0\0" + b"\0\x06custom\x04base" + bytes(8)
                  + b"\x02\x01\x1c" + bytes(9) + b"\x02\x04base\x02\x01\x1c" + bytes(4)
                  + b"\x07example\x01\0\0" + bytes(4))
        save = self.first / "saves/custom.zip"
        save.write_bytes(package({"world/level-init.dat": header,
                                  "world/level.datmetadata": len(header).to_bytes(8, "little"),
                                  "world/level.dat0": zlib.compress(header)}))
        self.cmd("sync_save", name=save.name)
        self.assertTrue(self.c.view()["preview"]["can_apply"])
        self.assertEqual(self.cmd("apply")["catalog"]["enabled_mods"], 2)

    def test_wrong_save_or_missing_game(self):
        self.cmd("sync_save", name="../A.zip", expected=400)
        self.cmd("sync_save", name="A.zip", expected=400)
        self.cmd("select_version", version="9.9.9", channel="pinned", expected=400)
        self.assertIsNone(self.c.view()["desired"])


if __name__ == "__main__":
    unittest.main()
