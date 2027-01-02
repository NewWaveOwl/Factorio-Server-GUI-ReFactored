"""Exercise private mod reuse on cache misses with the scripted game."""
import os

from compatibility import fingerprint
from dashboard_content import configured


class PreviewMods:
    def test_preview_reuses_only_engine_mods(self):
        self.stage_host(content=configured)
        admin = self.launch_host()
        source = self.state / "game/mods"
        before = fingerprint(source)
        pack = dict(new_server=True, pack={"base": "2.1.28"}, startup={"lab-toggle": False})
        self.world(admin, "discover", **pack)
        mods = self.state / ".preview-mods-v1/mods"
        asset = mods / "library_2.0.0.zip"
        self.assertFalse(asset.samefile(source / asset.name))
        identity = (mods.stat().st_ino, asset.stat().st_ino)
        mutable = {name: (mods / name).read_bytes() for name in ("mod-list.json", "mod-settings.dat")}
        self.assertTrue(self.world(admin, "discover", **pack)["cached"])
        request = self.draft()
        for seed in (777, 778):
            for name in mutable:
                (mods / name).write_bytes(b"rewritten by the engine")
            request["draft"]["settings"]["seed"] = seed
            result = self.world(admin, "preview", **pack, **request)
            self.assertFalse(result.get("cached"))
            self.assertEqual(identity, (mods.stat().st_ino, asset.stat().st_ino))
            for name, data in mutable.items():
                self.assertEqual((mods / name).read_bytes(), data)
        # Alter an immutable package while preserving size and mtime.
        original = asset.read_bytes()
        stat = asset.stat()
        asset.write_bytes(bytes(len(original)))
        os.utime(asset, ns=(stat.st_atime_ns, stat.st_mtime_ns))
        request["draft"]["settings"]["seed"] += 1
        result = self.world(admin, "preview", **pack, **request)
        self.assertEqual(asset.read_bytes(), original)
        self.world(admin, "export", preview=result["preview"], **pack, **request)
        self.assertFalse(mods.exists())
        self.assertEqual(fingerprint(source), before)

    def test_preview_replaces_pack_on_selection_change(self):
        self.stage_vanilla()
        admin = self.launch_host()
        mods = self.state / ".preview-mods-v1/mods"
        self.world(admin, "discover", new_server=True)
        self.assertTrue((mods / "lab-fixture").is_file())
        self.world(admin, "discover", new_server=True, vanilla=True)
        self.assertEqual([p.name for p in mods.iterdir()], ["mod-list.json"])
        directory = mods.stat().st_ino
        (mods / "mod-settings.dat").write_bytes(b"generated")
        self.world(admin, "preview", new_server=True, vanilla=True, **self.draft())
        self.assertEqual(directory, mods.stat().st_ino)
        self.assertFalse((mods / "mod-settings.dat").exists())
        self.assertTrue(self.world(admin, "discover", new_server=True)["cached"])
        self.assertFalse(mods.exists())
        self.world(admin, "preview", new_server=True, **self.draft())
        self.assertTrue((mods / "lab-fixture").is_file())

    def test_preview_ignores_foreign_slot(self):
        self.stage_host()
        admin = self.launch_host()
        slot = self.state / ".preview-mods-v1"
        slot.mkdir()
        (slot / "owner").write_bytes(b"unrelated")
        self.world(admin, "discover")
        self.world(admin, "preview", **self.draft())
        self.assertEqual((slot / "owner").read_bytes(), b"unrelated")
        self.assertFalse((slot / "mods").exists())
