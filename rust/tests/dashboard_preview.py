"""Exercise private mod reuse on cache misses with the scripted game."""
import os
import shutil
import time
from concurrent.futures import ThreadPoolExecutor
from unittest.mock import patch

import requests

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

    def test_preview_preserves_unmarked_replacement(self):
        self.stage_host()
        admin = self.launch_host()
        self.world(admin, "discover")
        slot = self.state / ".preview-mods-v1"
        slot.rename(self.state / "displaced")
        slot.mkdir()
        (slot / "private").write_bytes(b"unrelated")
        before = fingerprint(slot)
        self.world(admin, "preview", **self.draft())
        self.assertEqual(before, fingerprint(slot))

    def test_preview_preserves_replaced_directories(self):
        self.stage_host(content=configured)
        admin = self.launch_host()
        pack = dict(new_server=True, pack={"base": "2.1.28"})
        self.world(admin, "discover", **pack)
        slot = self.state / ".preview-mods-v1"
        moved = self.state / "original"
        slot.rename(moved)
        # Even a copied valid marker cannot authorize a new physical directory.
        shutil.copytree(moved, slot)
        (slot / "mods/keep").write_bytes(b"unrelated")
        selected = self.state / ".selected-mods-v1/selected-mods"
        selected.rename(self.state / "former-selection")
        selected.mkdir()
        (selected / "keep").write_bytes(b"private")
        before = fingerprint(slot), fingerprint(selected)
        request = self.draft()
        for seed in (113, 114):
            request["draft"]["settings"]["seed"] = seed
            self.assertFalse(self.world(admin, "preview", **pack, **request).get("cached"))
            self.assertEqual(before, (fingerprint(slot), fingerprint(selected)))
            self.stop()
            admin = self.launch_host()
            self.assertTrue(self.world(admin, "discover", **pack)["cached"])
            self.assertEqual(before, (fingerprint(slot), fingerprint(selected)))

    def test_preview_rebuilds_missing_or_damaged_selection(self):
        self.stage_host(content=configured)
        admin = self.launch_host()
        pack = dict(new_server=True, pack={"base": "2.1.28"}, startup={"lab-toggle": False})
        self.world(admin, "discover", **pack)
        selected = self.state / ".selected-mods-v1/selected-mods"

        def contents():
            return {p.relative_to(selected): p.read_bytes() for p in selected.rglob("*") if p.is_file()}

        before = contents()
        request = self.draft()
        shutil.rmtree(selected)
        self.assertTrue(self.world(admin, "discover", **pack)["cached"])
        self.world(admin, "preview", **pack, **request)
        self.assertEqual(before, contents())
        shutil.rmtree(selected.parent)
        request["draft"]["settings"]["seed"] += 1
        self.world(admin, "preview", **pack, **request)
        self.assertEqual(before, contents())
        asset = selected / "library_2.0.0.zip"
        stat = asset.stat()
        asset.write_bytes(bytes(stat.st_size))
        os.utime(asset, ns=(stat.st_atime_ns, stat.st_mtime_ns))
        request["draft"]["settings"]["seed"] += 1
        self.world(admin, "preview", **pack, **request)
        self.assertEqual(before, contents())
        (selected / "mod-settings.dat").unlink()
        request["draft"]["settings"]["seed"] += 1
        self.world(admin, "preview", **pack, **request)
        self.assertEqual(before, contents())

    def test_preview_bounds_selections_after_termination(self):
        self.stage_host(content=configured)
        pack = dict(new_server=True, pack={"base": "2.1.28"})
        slot = self.state / ".selected-mods-v1"
        scratch = self.root / "scratch"
        scratch.mkdir()
        request = self.draft()
        for seed in range(3):
            with patch.dict(os.environ, {k: str(scratch) for k in ("TEMP", "TMP", "TMPDIR")}):
                admin = self.launch_host()
            self.assertFalse(slot.exists())
            self.assertFalse((self.state / ".preview-mods-v1").exists())
            self.world(admin, "discover", **pack)
            request["draft"]["settings"]["seed"] = seed
            self.world(admin, "preview", **pack, **request)
            self.assertTrue((slot / "selected-mods/library_2.0.0.zip").is_file())
            self.stop()
            self.assertFalse(list(scratch.glob("refactored-pack-*")))
            self.assertFalse(list(self.state.glob(".map-job-*")))
            if seed == 1:
                # Simulate interruption after detaching but before deleting.
                (slot / "selected-mods").rename(slot / "retired")

    def test_preview_uses_spare_when_job_path_is_foreign(self):
        self.stage_host()
        foreign = self.state / ".map-job-v1"
        (foreign / "work/run/mods").mkdir(parents=True)
        (foreign / "work/run/mods/private").write_bytes(b"unrelated")
        before = fingerprint(foreign)
        admin = self.launch_host()
        self.world(admin, "discover")
        self.world(admin, "preview", **self.draft())
        self.assertEqual(before, fingerprint(foreign))
        self.assertFalse((self.state / ".map-job-v1-spare").exists())

    def test_regeneration_recovers_interrupted_reader(self):
        self.stage_host(content=lambda game, mods: (mods / "hold-reader").touch())
        admin = self.launch_host()
        slot = self.state / ".map-job-v1"
        check = slot / "work/check"

        def wait_for(predicate):
            deadline = time.monotonic() + 12
            while not predicate():
                self.assertLess(time.monotonic(), deadline)
                time.sleep(0.05)

        with ThreadPoolExecutor(1) as pool:
            response = pool.submit(self.world, admin, "regenerate", previous="World.zip",
                                   name="Interrupted", seed_mode="same")
            try:
                wait_for(lambda: (check / "reader-started").exists() and
                         b" generating" in (check / ".runtime-owner").read_bytes())
                self.proc.terminate()
                self.proc.wait(timeout=5)
                self.proc.stdout.close()
                self.proc.stderr.close()
                self.proc = None
                self.launch_host()
                self.assertTrue((check / "mods/hold-reader").is_file())
            finally:
                if check.is_dir():
                    (check / "finish-reader").touch()
            with self.assertRaises(requests.RequestException):
                response.result(timeout=5)
        wait_for(lambda: not slot.exists())
        self.assertFalse((self.state / "game/saves/Map-Interrupted.zip").exists())

    def test_preview_recovers_interrupted_jobs(self):
        def slow(game, mods):
            (mods / "hold-preview").touch()
            (mods / "payload.bin").write_bytes(bytes(1024 * 1024))

        self.stage_host(content=slow)
        admin = self.launch_host()
        original = fingerprint(self.state / "game/mods")
        slot = self.state / ".map-job-v1"
        run = slot / "work/run"

        def wait_for(predicate):
            deadline = time.monotonic() + 12
            while not predicate():
                self.assertLess(time.monotonic(), deadline)
                time.sleep(0.05)

        for seed in (801, 802):
            self.world(admin, "discover")
            req = self.draft()
            req["draft"]["settings"]["seed"] = seed
            with ThreadPoolExecutor(1) as pool:
                response = pool.submit(self.world, admin, "preview", **req)
                try:
                    wait_for(lambda: (run / "preview-started").exists() and
                             b" generating" in (run / ".runtime-owner").read_bytes())
                    # A surviving Windows child can keep pipe handles open.
                    # Wait for the manager itself, without waiting for pipe EOF.
                    self.proc.terminate()
                    self.proc.wait(timeout=5)
                    self.proc.stdout.close()
                    self.proc.stderr.close()
                    self.proc = None
                    if seed == 801:
                        # Keep the child alive across startup. Even a valid copy
                        # of the signed marker cannot authorize a different slot.
                        spare = self.state / ".map-job-v1-spare"
                        spare.mkdir()
                        shutil.copy2(slot / "owner", spare / "owner")
                        (spare / "work").mkdir()
                        (spare / "work/private").write_bytes(b"unrelated")
                        before = fingerprint(spare)
                        admin = self.launch_host()
                        self.assertEqual(before, fingerprint(spare))
                        self.assertTrue((run / "mods/payload.bin").exists())
                finally:
                    if run.is_dir():
                        (run / "finish-preview").touch()
                with self.assertRaises(requests.RequestException):
                    response.result(timeout=5)
            if seed == 802:
                wait_for(lambda: (run / "preview.png").exists())
                admin = self.launch_host()
            wait_for(lambda: not slot.exists())
            self.assertEqual(before, fingerprint(spare))
            self.assertEqual(original, fingerprint(self.state / "game/mods"))
