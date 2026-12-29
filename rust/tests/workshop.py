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
        # Both names are valid and covered by the original installation digest.
        binary = source / "servers/versions/2.1.28/bin/x64/factorio"
        shutil.copy2(binary, binary.with_suffix(".exe"))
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

    def restart(self):
        self.c.stop()
        self.c = Client(self.lab)
        self.cmd = self.c.command

    def install_extra(self):
        self.upload(package({
            "factorio/data/base/info.json": '{"name":"base","version":"2.1.29"}',
            "factorio/bin/x64/factorio": b"placeholder",
        }), "2.1.29")
        self.cmd("install", version="2.1.29")
        return self.servers / "versions/2.1.29"

    def test_disabled_missing_pin_survives_apply_and_rollback(self):
        with tempfile.TemporaryDirectory() as temp:
            source = Path(temp) / "source"
            fixture(source)
            path = Path("servers/instances/1/mods/mod-list.json")
            original = json.loads((source / path).read_text())
            original["mods"].append(dict(name="gone", version="1.2.0", enabled=False, extra=9))
            write_json(source / path, original)
            lab = Path(temp) / "lab"
            client = Client(lab, source)
            try:
                client.command("reset")
                self.assertTrue(client.view()["preview"]["can_apply"])
                client.command("pin", name="example", version="1.0.0")
                client.command("apply")
                self.assertFalse((lab / "snapshot" / path.parent / "gone_1.2.0.zip").exists())
                client.command("rollback")
                client.command("clear")
                client.command("apply")
                self.assertTrue(client.view()["can_rollback"])
                client.command("rollback")
                restored = lab / "snapshot" / path
                self.assertEqual(original["mods"][1], json.loads(restored.read_text())["mods"][1])
                client.command("toggle", name="gone", value=True)
                self.assertFalse(client.view()["preview"]["can_apply"])
                client.command("apply", expected=400)
            finally:
                client.stop()

    def test_repeat_verification_preserves_distinct_backup_across_restart(self):
        original = snapshot(self.first / "mods")
        self.cmd("reset")
        self.cmd("apply")
        self.assertFalse(self.c.view()["can_rollback"])
        self.cmd("pin", name="example", version="1.0.0")
        first = self.cmd("apply")
        self.assertEqual(first["catalog"]["enabled_mods"], 2)
        self.assertEqual(self.c.view()["preview"]["changes"], [])
        for _ in range(2):
            self.assertEqual(self.cmd("apply")["catalog"], first["catalog"])
        self.restart()
        self.assertTrue(self.c.view()["can_rollback"])
        self.assertEqual(self.cmd("rollback")["catalog"]["enabled_mods"], 1)
        self.assertEqual(snapshot(self.first / "mods"), original)
        self.assertEqual(self.cmd("rollback")["catalog"]["enabled_mods"], 2)

    def test_missing_backup_not_advertised(self):
        self.cmd("pin", name="example", version="1.0.0")
        self.cmd("apply")
        old = next((self.lab / "transactions").glob("*/old"))
        old.rename(old.with_name("unavailable"))
        self.assertFalse(self.c.view()["can_rollback"])
        self.cmd("rollback", expected=400)

    def test_recover_uninstall_before_and_after_quarantine(self):
        installed = self.install_extra()
        before = snapshot(installed)
        op_id = "a" * 64
        for moved in (False, True):
            self.c.stop()
            state = json.loads((self.lab / "state.json").read_text())
            pending = self.lab / "pending.json"
            write_json(pending, dict(transaction=op_id, remove_version="2.1.29",
                                     revision=state["revision"],
                                     digest=state["versions"]["2.1.29"]["digest"]))
            if moved:
                installed.rename(self.lab / "transactions" / op_id)
            self.restart()
            self.assertFalse(pending.exists())
            self.assertEqual(snapshot(installed), before)
            self.assertIn("2.1.29", self.c.view()["versions"])
        self.cmd("uninstall", version="2.1.29")
        self.assertFalse(installed.exists())
        self.cmd("install", version="2.1.29")
        self.assertEqual(snapshot(installed), before)

    def test_recovery_refuses_changed_quarantine(self):
        installed = self.install_extra()
        self.c.stop()
        state = json.loads((self.lab / "state.json").read_text())
        op_id = "c" * 64
        pending = self.lab / "pending.json"
        write_json(pending, dict(transaction=op_id, remove_version="2.1.29",
                                 revision=state["revision"],
                                 digest=state["versions"]["2.1.29"]["digest"]))
        retired = installed.rename(self.lab / "transactions" / op_id)
        (retired / "bin/x64/factorio").write_bytes(b"changed")
        with self.assertRaisesRegex(RuntimeError, "version removal conflicts"):
            Client(self.lab)
        self.assertTrue(pending.exists())
        self.assertTrue(retired.is_dir())
        self.assertFalse(installed.exists())

    def test_recover_committed_uninstall(self):
        installed = self.install_extra()
        state = json.loads((self.lab / "state.json").read_text())
        self.cmd("uninstall", version="2.1.29")
        self.c.stop()
        committed = json.loads((self.lab / "state.json").read_text())
        pending = self.lab / "pending.json"
        write_json(pending, dict(transaction=committed["last_transaction"], remove_version="2.1.29",
                                 revision=state["revision"],
                                 digest=state["versions"]["2.1.29"]["digest"]))
        self.restart()
        self.assertFalse(pending.exists())
        self.assertFalse(installed.exists())
        self.assertNotIn("2.1.29", self.c.view()["versions"])
        self.cmd("install", version="2.1.29")

    def test_pre_journal_missing_version_can_be_reinstalled(self):
        installed = self.install_extra()
        self.c.stop()
        installed.rename(self.lab / "transactions" / ("b" * 64))
        self.restart()
        self.assertNotIn("2.1.29", self.c.view()["versions"])
        self.cmd("select_version", version="2.1.29", channel="pinned", expected=400)
        self.cmd("install", version="2.1.29")
        self.assertTrue(installed.is_dir())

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

    def test_pack_link_freezes_artifacts_across_servers_and_restarts(self):
        self.cmd("pin", name="example", version="1.0.0")
        self.cmd("pin", name="later", version="1.0.0")
        self.cmd("toggle", name="later", value=False)
        self.cmd("save_pack", name="frozen")
        self.cmd("share", name="frozen")
        link = "/share/" + self.c.view()["shares"]["frozen"]

        def contents(path, public=True):
            data = self.c.request(path, token=not public, raw=True)
            with zipfile.ZipFile(io.BytesIO(data)) as archive:
                return {name: archive.read(name) for name in archive.namelist()}

        original = contents(link)
        self.assertIn("example_1.0.0.zip", original)
        self.assertNotIn("later_1.0.0.zip", original)
        revision = self.c.view("2")["revision"]
        uploaded = mod("later")
        self.c.request(f"/api/upload/2/{revision}/mod", uploaded)
        self.assertEqual(contents(link), original)
        self.restart()
        self.assertEqual(contents(link), original)
        current = contents("/api/export/pack/frozen", public=False)
        self.assertEqual(current["later_1.0.0.zip"], uploaded)
        self.cmd("share", name="frozen")
        self.c.request(link, token=False, expected=404)
        renewed = "/share/" + self.c.view()["shares"]["frozen"]
        self.assertEqual(contents(renewed), current)
        self.cmd("save_pack", name="frozen")
        self.c.request(renewed, token=False, expected=404)

    def test_legacy_link_requires_explicit_reshare(self):
        self.cmd("save_pack", "2", name="legacy")
        self.c.stop()
        path = self.lab / "state.json"
        state = json.loads(path.read_text())
        state.pop("shared_packs", None)
        key = "a" * 64
        state["shares"] = {"legacy": key}
        write_json(path, state)
        self.restart()
        self.assertNotIn("legacy", self.c.view()["shares"])
        self.c.request("/share/" + key, token=False, expected=404)
        self.cmd("share", name="legacy")
        renewed = self.c.view()["shares"]["legacy"]
        self.assertNotEqual(renewed, key)
        self.c.request("/share/" + renewed, token=False, raw=True)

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

    def stage_version_switch(self):
        binary = self.servers / "versions/2.1.28/bin/x64/factorio"
        distribution = package({
            "factorio/data/base/info.json": '{"name":"base","version":"2.1.29"}',
            "factorio/version.fixture": "2.1.29",
            "factorio/bin/x64/factorio": binary.read_bytes()})
        self.upload(distribution, "2.1.29")
        self.cmd("install", version="2.1.29")
        self.cmd("select_version", version="2.1.29", channel="experimental")

    def test_reverification_rejects_external_game_switch(self):
        self.stage_version_switch()
        self.cmd("reset")
        self.cmd("apply")
        before = self.c.view()
        catalog = self.servers / "servers.json"
        data = json.loads(catalog.read_text())
        row = data["servers"][0]
        row["version"] = "2.1.29"
        for field in ("version_dir", "factorio_binary", "base_mod_dir"):
            row["paths"][field] = row["paths"][field].replace("2.1.28", "2.1.29")
        write_json(catalog, data)
        self.cmd("apply", expected=400)
        after = self.c.view()
        for key in ("installed", "generation", "revision", "catalog"):
            self.assertEqual(after[key], before[key])
        self.assertEqual(json.loads(catalog.read_text()), data)
        self.assertFalse((self.first / ".runtime-owner").exists())

    def test_apply_rejects_external_executable_change_even_at_same_version(self):
        self.cmd("reset")
        catalog = self.servers / "servers.json"
        data = json.loads(catalog.read_text())
        paths = data["servers"][0]["paths"]
        paths["factorio_binary"] += ".exe"
        write_json(catalog, data)
        self.cmd("apply", expected=400)
        self.cmd("pin", name="example", version="1.0.0")
        self.cmd("apply", expected=400)
        self.assertEqual(json.loads(catalog.read_text()), data)
        self.assertEqual(self.c.view()["generation"], 0)

    def test_cannot_replace_an_unrestorable_game(self):
        self.stage_version_switch()
        (self.servers / "versions/2.1.28/version.fixture").write_bytes(b"changed")
        before = snapshot(self.first)
        error = self.cmd("apply", expected=400)
        self.assertIn(b"current installation changed", error)
        self.assertEqual(snapshot(self.first), before)
        self.assertFalse(self.c.view()["can_rollback"])

    def test_successful_switch_and_rollback(self):
        self.stage_version_switch()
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
