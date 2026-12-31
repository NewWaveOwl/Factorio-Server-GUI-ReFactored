"""Exercise M4 through separate manager processes with a loopback engine."""
import json
import shutil
import struct
import subprocess
import tempfile
import time
import unittest
import zipfile
import zlib
from pathlib import Path

from compatibility import CLI, SUFFIX, TARGET, link_directory
from fixtures import SECRET, write_json


def preview_png():
    def chunk(tag, data):
        return (struct.pack(">I", len(data)) + tag + data
                + struct.pack(">I", zlib.crc32(tag + data)))
    header = struct.pack(">2I5B", 512, 512, 8, 0, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(bytes(513 * 512))) + chunk(b"IEND", b""))


def archive(path, level=b"original"):
    with zipfile.ZipFile(path, "w") as out:
        out.writestr("World/level-init.dat", b"init")
        out.writestr("World/level.dat0", zlib.compress(level))
        out.writestr("World/level.datmetadata", struct.pack("<Q", len(level)))


def pack(path, modded):
    mods = [{"name": "base", "enabled": True}]
    resource = "alien" if modded else "coal"
    if modded:
        mods.append({"name": "example", "enabled": True})
        write_json(path / "example/info.json", {"name": "example", "version": "1.2.3"})
    write_json(path / "mod-list.json", {"mods": mods})
    write_json(path / "catalog.json", {
        "planet": {
            "nauvis": {"map_gen_settings": {"autoplace_controls": {resource: {}}}},
            "ice": {"map_gen_settings": {"autoplace_controls": {"snow": {}}}},
            "scripted": {},
        },
        "autoplace-control": {resource: {"richness": True, "category": "resource"},
                              "snow": {"richness": False, "category": "terrain"}},
        "map-settings": {"map-settings": {"difficulty_settings": {"technology_price_multiplier": 1}}},
        "map-gen-presets": {"default": {"trial": {
            "basic_settings": {"starting_area": 1 / 6, "autoplace_controls": {
                resource: {"frequency": "very-low", "size": "big", "richness": "very-good"}}},
            "advanced_settings": {"difficulty_settings": {"technology_price_multiplier": 3}}}}},
    })
    (path / "lab-fixture").touch()
    (path / "preview.png").write_bytes(preview_png())
    archive(path / "world.bin", b"created")


class Worlds(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.lab = self.root / "lab"
        self.index = self.lab / "worlds.json"
        self.game = self.root / "game"
        binary = self.game / "bin/x64" / ("factorio" + SUFFIX)
        binary.parent.mkdir(parents=True)
        shutil.copy2(TARGET / ("lab-engine" + SUFFIX), binary)
        write_json(self.game / "data/base/info.json", {"name": "base", "version": "2.1.28"})
        write_json(self.game / "data/server-settings.example.json", {"opaque": SECRET})
        self.source = self.root / "original.zip"
        archive(self.source)
        pack(self.root / "base", False)
        pack(self.root / "modded", True)
        self.call("init")
        self.a, self.b = self.add(), self.add()
        self.world = dict(server=self.a, name="Factory.zip")
        self.call("upload", **self.world, file=str(self.source))

    def call(self, op, fail=False, trust=False, **kw):
        command = [CLI, "worlds", "--lab", self.lab]
        if trust:
            command.append("--trust-game")
        r = subprocess.run(command, input=json.dumps(dict(op=op, **kw)), text=True,
                           capture_output=True, timeout=30)
        self.assertEqual(r.returncode, int(fail), r.stdout + r.stderr)
        self.assertNotIn(SECRET, r.stdout + r.stderr)
        self.assertNotIn(str(self.root), r.stdout + r.stderr)
        return r.stderr if fail else json.loads(r.stdout)

    def add(self, mods="base"):
        return self.call("add", install=str(self.game), version="2.1.28",
                         mods=str(self.root / mods))["server"]

    def backup(self):
        return self.call("backup", **self.world)["backup"]

    def due(self, fail=False):
        state = json.loads(self.index.read_text())
        state["servers"][self.a]["schedule"]["next"] = 0
        write_json(self.index, state)
        return self.call("tick", server=self.a, fail=fail)

    def live_path(self, server, name):
        key = self.call("status", server=server)["saves"][name]["key"]
        return self.lab / "instances" / server / (key + ".zip")

    def alias_live_save(self, backup, server=None, name="Factory.zip"):
        original = self.live_path(server or self.a, name)
        recovery = self.lab / "vault" / (backup + ".zip")
        recovery.unlink()
        recovery.hardlink_to(original)
        return original, recovery

    def verify(self, backup):
        args = dict(source=self.a, destination=self.b, backup=backup)
        self.assertEqual(self.call("rehearse", trust=True, **args)["confirmed_exits"], 2)

    def apply(self, action):
        plan = self.call("plan", action=action)
        return self.call("apply", action=action, confirmation=plan["confirmation"])

    def restore(self, backup):
        return dict(kind="restore", source=self.a, backup=backup,
                    destination=self.b, name="Restored.zip")

    def test_cross_instance_restore_restart_and_independent_archive(self):
        backup = self.backup()
        action = self.restore(backup)
        self.call("upload", server=self.b, name="Already.zip", file=str(self.source))
        self.apply(action)
        self.call("plan", action=action, fail=True)
        target = self.call("status", server=self.b)
        self.assertEqual(set(target["saves"]), {"Already.zip", "Restored.zip"})
        self.call("select", server=self.b, name="Restored.zip")
        self.verify(backup)
        self.apply(dict(kind="delete_save", **self.world))
        result = self.call("export", source=self.a, backup=backup)
        self.assertEqual((self.lab / "exports" / result["file"]).read_bytes(),
                         self.source.read_bytes())
        self.assertEqual(self.call("status", server=self.a)["saves"], {})
        self.assertEqual(self.call("status", server=self.b)["selected"], "Restored.zip")

    def test_restore_rechecks_destination_and_corruption(self):
        backup = self.backup()
        action = self.restore(backup)
        self.call("plan", action=dict(action, destination=self.add("modded")), fail=True)
        other = self.add()
        token = self.call("plan", action=action)["confirmation"]
        self.call("apply", action=dict(action, destination=other), confirmation=token, fail=True)
        marker = self.lab / "instances" / self.b / ".runtime-owner"
        marker.touch()
        self.call("apply", action=action, confirmation=token, fail=True)
        marker.unlink()
        archive(self.lab / "vault" / (backup + ".zip"), b"different valid world")
        self.call("apply", action=action, confirmation=token, fail=True)
        self.assertFalse(self.call("status", server=self.b)["saves"])
        self.call("download", **self.world)

    def test_stages_never_appear_and_failed_upload_preserves_original(self):
        before = self.index.read_bytes()
        bad = self.root / "bad.zip"
        bad.write_bytes(self.source.read_bytes()[:-14])
        for name in ("bad.zip", "../escape.zip", ".fsm-save-A.zip", "Load Latest.zip"):
            self.call("upload", server=self.a, name=name, file=str(bad), fail=True)
        self.call("upload", server=self.a, name="factory.zip", file=str(self.source), fail=True)
        directory = self.lab / "instances" / self.a
        staged = self.root / ".fsm-save-interrupted"
        staged.mkdir()
        shutil.copyfile(self.source, staged / "World.zip")
        self.call("upload", server=self.a, name="Staged.zip",
                  file=str(staged / "World.zip"), fail=True)
        (directory / "partial.zip").write_bytes(b"partial")
        result = self.call("download", server=self.a, name="Load Latest")
        self.assertEqual((self.lab / "exports" / result["file"]).read_bytes(),
                         self.source.read_bytes())
        self.assertEqual(before, self.index.read_bytes())

    def test_backup_must_be_an_independent_copy_before_wipe(self):
        backup = self.backup()
        self.verify(backup)
        action = dict(kind="wipe", server=self.a)
        plan = self.call("plan", action=action)
        original, recovery = self.alias_live_save(backup)
        self.call("apply", action=action, confirmation=plan["confirmation"], fail=True)
        self.assertTrue(original.exists())
        recovery.unlink()
        shutil.copyfile(original, recovery)
        self.apply(action)
        self.assertTrue(recovery.exists())
        self.assertFalse(self.call("status", server=self.a)["saves"])

    def test_scheduler_resumes_and_skips_busy_peer(self):
        for server in (self.a, self.b):
            self.call("schedule", server=server, interval_seconds=3600, keep=2)
        state = json.loads(self.index.read_text())
        for server in state["servers"].values():
            server["schedule"]["next"] = 0
        write_json(self.index, state)
        (self.lab / "instances" / self.b / ".runtime-owner").touch()
        watcher = subprocess.Popen([CLI, "worlds", "--lab", self.lab, "--watch"],
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline and watcher.poll() is None:
                if json.loads(self.index.read_text())["backups"]:
                    break
                time.sleep(0.05)
        finally:
            if watcher.poll() is None:
                watcher.terminate()
            watcher.wait(timeout=5)
        self.assertEqual(len(self.call("backups", server=self.a)["backups"]), 1)
        self.assertFalse(self.call("backups", server=self.b)["backups"])
        self.assertIn("next", self.call("tick", server=self.a))

    def test_unavailable_vault_and_outside_links_fail_closed(self):
        outside = self.root / "outside"
        vault = self.lab / "vault"
        vault.rename(outside)
        link_directory(vault, outside)
        self.call("backup", fail=True, **self.world)
        self.assertFalse(list(outside.iterdir()))
        self.assertFalse(self.call("backups")["backups"])

    def test_recovery_gate_for_wipe_deletion_and_pins(self):
        wipe = dict(kind="wipe", server=self.a)
        delete = dict(kind="delete_instance", server=self.a)
        for action in [wipe, delete, dict(kind="delete_save", **self.world)]:
            self.call("plan", action=action, fail=True)
        backup = self.backup()
        self.call("plan", action=wipe, fail=True)
        self.verify(backup)
        removal = dict(kind="delete_backup", source=self.a, backup=backup)
        self.call("plan", action=removal, fail=True)
        other = self.backup()
        self.verify(other)
        self.call("metadata", source=self.a, backup=backup, pinned=True, label="Milestone")
        self.call("plan", action=removal, fail=True)
        self.call("metadata", source=self.a, backup=backup, pinned=False)
        self.apply(removal)
        token = self.call("plan", action=wipe)["confirmation"]
        self.call("upload", server=self.a, name="New.zip", file=str(self.source))
        self.call("apply", action=wipe, confirmation=token, fail=True)
        self.call("plan", action=delete, fail=True)
        second = self.call("backup", server=self.a, name="New.zip")["backup"]
        self.verify(second)
        self.apply(delete)
        self.assertNotIn(self.a, self.call("list")["servers"])
        self.apply(self.restore(other))

    def test_retention_only_after_successful_replacement(self):
        self.call("schedule", server=self.a, interval_seconds=60, keep=1)
        first = self.due()["backup"]
        self.verify(first)
        self.call("metadata", source=self.a, backup=first, pinned=True, label="Keep")
        old = self.due()["backup"]
        self.assertIn("next", self.call("tick", server=self.a))
        key = self.call("status", server=self.a)["saves"]["Factory.zip"]["key"]
        source = self.lab / "instances" / self.a / (key + ".zip")
        source.write_bytes(b"interrupted")
        self.due(fail=True)
        self.assertIn(old, self.call("backups")["backups"])
        shutil.copyfile(self.source, source)
        fresh = self.due()
        self.assertEqual(fresh["pruned"], 1)
        saved = self.call("backups")["backups"]
        self.assertEqual(set(saved), {first, fresh["backup"]})
        self.assertEqual(saved[first]["label"], "Keep")

    def test_delete_rechecks_independence_after_confirmation(self):
        safe, alias = self.backup(), self.backup()
        self.verify(safe)
        self.verify(alias)
        action = dict(kind="delete_backup", source=self.a, backup=safe)
        plan = self.call("plan", action=action)
        self.alias_live_save(alias)
        self.call("apply", action=action, confirmation=plan["confirmation"], fail=True)
        self.call("plan", action=action, fail=True)
        self.call("export", source=self.a, backup=safe)

    def test_retention_keeps_independent_proof_over_pinned_alias(self):
        self.call("schedule", server=self.a, interval_seconds=60, keep=1)
        safe, alias = sorted([self.due()["backup"], self.due()["backup"]])
        self.verify(safe)
        self.verify(alias)
        self.call("metadata", source=self.a, backup=alias, pinned=True)
        self.alias_live_save(alias)
        self.due()
        self.assertIn(safe, self.call("backups")["backups"])
        self.call("plan", action=dict(kind="wipe", server=self.a))

    def test_full_index_retries_leave_no_archive(self):
        self.call("schedule", server=self.a, interval_seconds=60, keep=1)
        state = json.loads(self.index.read_text())
        server = state["servers"][self.a]
        server["schedule"]["next"] = 0
        server["settings"]["opaque"] = ""
        size = len(json.dumps(state, separators=(",", ":"), ensure_ascii=False).encode())
        server["settings"]["opaque"] = "x" * (8 * 1024 * 1024 - size - 32)
        before = json.dumps(state, separators=(",", ":"), ensure_ascii=False).encode()
        self.index.write_bytes(before)
        for _ in range(2):
            self.assertIn("index full", self.call("tick", server=self.a, fail=True))
        self.assertEqual(self.index.read_bytes(), before)
        self.assertEqual(list((self.lab / "vault").iterdir()), [])

    def test_peer_alias_cannot_authorize_backup_deletion(self):
        safe, alias = self.backup(), self.backup()
        self.verify(safe)
        self.verify(alias)
        self.apply(self.restore(alias))
        delete = dict(kind="delete_backup", source=self.a, backup=safe)
        plan = self.call("plan", action=delete)
        peer, _ = self.alias_live_save(alias, self.b, "Restored.zip")
        self.call("apply", action=delete, confirmation=plan["confirmation"], fail=True)
        self.call("plan", action=delete, fail=True)
        peer.write_bytes(b"corrupt peer")
        self.call("export", source=self.a, backup=safe)

    def test_peer_alias_blocks_wipe_even_with_stale_peer_hash(self):
        backup = self.backup()
        self.verify(backup)
        peer = self.add("modded")
        other = self.root / "other.zip"
        archive(other, b"different bytes at registration")
        self.call("upload", server=peer, name="Elsewhere.zip", file=str(other))
        wipe = dict(kind="wipe", server=self.a)
        plan = self.call("plan", action=wipe)
        # The live bytes changed outside the manager. Neither name, pack nor
        # indexed digest matches the original save.
        shutil.copyfile(self.source, self.live_path(peer, "Elsewhere.zip"))
        self.alias_live_save(backup, peer, "Elsewhere.zip")
        self.call("apply", action=wipe, confirmation=plan["confirmation"], fail=True)
        self.call("rehearse", source=self.a, destination=self.b,
                  backup=backup, trust=True, fail=True)
        self.call("download", **self.world)

    def test_retention_ignores_pinned_proof_linked_to_peer(self):
        self.call("schedule", server=self.a, interval_seconds=60, keep=1)
        safe, alias = self.due()["backup"], self.due()["backup"]
        self.verify(safe)
        self.verify(alias)
        self.apply(self.restore(alias))
        self.call("metadata", source=self.a, backup=alias, pinned=True)
        self.alias_live_save(alias, self.b, "Restored.zip")
        result = self.due()
        self.assertIn(safe, self.call("backups")["backups"])
        self.assertIn(alias, result["retention"]["damaged"])
        self.assertEqual(result["pruned"], 0)

    def test_rehearsal_after_loss_of_original(self):
        backup = self.backup()
        original = self.live_path(self.a, "Factory.zip")
        original.unlink()
        self.apply(self.restore(backup))
        self.verify(backup)
        self.assertFalse(original.exists())
        self.call("download", server=self.b, name="Restored.zip")
        self.call("download", **self.world, fail=True)

    def test_missing_duplicate_does_not_block_retention(self):
        self.verify(self.backup())
        self.call("upload", server=self.a, name="Duplicate.zip", file=str(self.source))
        self.call("select", **self.world)
        self.call("schedule", server=self.a, interval_seconds=60, keep=1)
        old = self.due()["backup"]
        self.live_path(self.a, "Duplicate.zip").unlink()
        result = self.due()
        self.assertEqual(result["pruned"], 1)
        self.assertNotIn(old, self.call("backups")["backups"])
        self.assertIsNone(result["retention"]["error"])

    def test_uninspectable_peer_is_not_treated_as_missing(self):
        backup = self.backup()
        self.verify(backup)
        self.apply(self.restore(backup))
        peer = self.live_path(self.b, "Restored.zip")
        if SUFFIX == ".exe":
            import _winapi
            handle = _winapi.CreateFile(str(peer), _winapi.GENERIC_READ, 0, 0,
                                        _winapi.OPEN_EXISTING, 0, 0)
            try:
                self.call("plan", action=dict(kind="wipe", server=self.a), fail=True)
                self.call("rehearse", source=self.a, destination=self.b,
                          backup=backup, trust=True, fail=True)
            finally:
                _winapi.CloseHandle(handle)
            self.call("plan", action=dict(kind="wipe", server=self.a))
        peer.unlink()
        outside = self.root / "outside"
        outside.mkdir()
        link_directory(peer, outside)
        self.call("plan", action=dict(kind="wipe", server=self.a), fail=True)
        self.call("rehearse", source=self.a, destination=self.b,
                  backup=backup, trust=True, fail=True)

    def test_invalid_schedule_preserves_active_job(self):
        self.call("schedule", server=self.a, interval_seconds=60, keep=5)
        active = self.index.read_bytes()
        for seconds, keep in [(0, 5), (60, 0), (59, 1), (60, 1001)]:
            self.call("schedule", server=self.a, interval_seconds=seconds, keep=keep, fail=True)
            self.assertEqual(self.index.read_bytes(), active)
        self.call("schedule", server=self.a, interval_seconds=0, keep=0)
        self.assertTrue(self.call("tick", server=self.a)["disabled"])

    def test_damaged_archive_does_not_block_healthy_retention(self):
        proof = self.backup()
        self.verify(proof)
        self.call("schedule", server=self.a, interval_seconds=60, keep=1)
        damaged = self.due()["backup"]
        path = self.lab / "vault" / (damaged + ".zip")
        path.write_bytes(b"damaged")
        for _ in range(3):
            result = self.due()
            self.assertIn(damaged, result["retention"]["damaged"])
            self.assertIn("next", self.call("tick", server=self.a))
            self.assertEqual(set(self.call("backups")["backups"]),
                             {proof, damaged, result["backup"]})
        self.assertEqual(path.read_bytes(), b"damaged")

    def test_wrong_executable_version_blocks_proof_and_discovery(self):
        version = "2.1.27"
        write_json(self.game / "data/base/info.json", {"name": "base", "version": version})
        server = self.call("add", install=str(self.game), mods=str(self.root / "base"),
                           version=version)["server"]
        args = dict(server=server, name="Mismatch.zip")
        self.call("upload", **args, file=str(self.source))
        backup = self.call("backup", **args)["backup"]
        error = self.call("rehearse", trust=True, fail=True, source=server,
                          backup=backup, destination=server)
        self.assertIn("version mismatch", error)
        self.assertIsNone(self.call("backups")["backups"][backup]["proof"])
        self.call("plan", action=dict(kind="wipe", server=server), fail=True)
        self.assertIn("version mismatch", self.call("discover", trust=True, fail=True, server=server))

    def test_settings_and_planet_specific_controls(self):
        modded = self.add("modded")
        self.call("discover", server=modded, fail=True)
        for server, resource in [(self.a, "coal"), (modded, "alien")]:
            planets = self.call("discover", trust=True, server=server)["planets"]
            self.assertEqual(planets["nauvis"], {resource: True})
            self.assertNotIn("scripted", planets)
        settings = dict(seed=1, width=0, height=64, peaceful_mode=True, starting_area=1,
                        autoplace_controls={"alien": dict(size=1, frequency=1, richness=1)})
        draft = dict(planet="nauvis", settings=settings)
        params = dict(name="Test.zip", server=modded, draft=draft, trust=True)
        self.call("preview", **dict(params, server=self.a), fail=True)
        self.call("preview", **dict(params, draft=dict(draft, planet="ice")), fail=True)
        token = self.call("preview", **params)["preview"]
        settings["seed"] = 2
        self.call("create", **params, preview=token, fail=True)
        settings["seed"] = 1
        self.call("settings", server=modded, patch={"name": "Test", "token": "no"}, fail=True)
        self.call("settings", server=modded, patch={"name": "Test"})
        self.call("create", **params, preview=token, fail=True)
        token = self.call("preview", **params)["preview"]
        self.call("create", **params, preview=token)
        self.call("create", **params, preview=token, fail=True)
        self.assertIn("Test.zip", self.call("status", server=modded)["saves"])
        (self.lab / "instances" / modded / "mods/mod-settings.dat").write_bytes(b"changed")
        self.call("preview", **params, fail=True)
        self.assertEqual(self.call("status", server=self.a)["catalog"]["planets"]["nauvis"],
                         {"coal": True})


if __name__ == "__main__":
    unittest.main(verbosity=2)
