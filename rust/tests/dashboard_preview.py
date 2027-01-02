"""Exercise private mod reuse on cache misses with the scripted game."""
import json
import os
import shutil
import time
from concurrent.futures import ThreadPoolExecutor
from unittest.mock import patch

import requests

from playwright.sync_api import expect, sync_playwright

from dashboard_recovery import button, sign_in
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

    def test_preview_worker_batch(self):
        def slow_tail(game, mods):
            (mods / "slow-batch").touch()

        self.stage_host(content=slow_tail)
        admin = self.launch_host()
        self.world(admin, "discover")
        request = self.draft()
        first = self.world(admin, "preview", warm=True, **request)
        # The first valid PNG is delivered while the same dedicated child
        # continues rendering the rest of this range.
        run = self.state / ".map-job-v1/work/run"
        self.assertTrue((run / ".runtime-owner").exists())
        for seed in (125, 127, 129, 123):
            request["draft"]["settings"]["seed"] = seed
            hit = self.world(admin, "preview", warm=True, **request)
            self.assertTrue(hit["cached"])
            self.assertNotEqual(hit["preview"], first["preview"])
        for seed in (124, 2**32-1):
            request["draft"]["settings"]["seed"] = seed
            self.assertFalse(self.world(admin, "preview", warm=True, **request).get("cached"))
        self.assertFalse(run.exists())

    def test_preview_superseded_batch_retains_working_mods(self):
        def fixture(game, mods):
            (mods / "slow-batch").touch()
            (mods / "payload.bin").write_bytes(bytes(1024 * 1024))

        self.stage_host(content=fixture)
        admin = self.launch_host()
        self.world(admin, "discover")
        work = self.state / ".preview-mods-v1/mods"
        payload = work / "payload.bin"
        identity = work.stat().st_ino, payload.stat().st_ino
        for base, offset in [(123, 0), (223, 2), (323, 20)]:
            with self.subTest(seed=base, offset=offset):
                request = self.draft()
                settings = request["draft"]["settings"]
                settings["seed"] = base
                self.world(admin, "preview", warm=True, **request)
                self.assertTrue((self.state / ".map-job-v1/work/run/.runtime-owner").is_file())
                settings["seed"] += offset
                if offset != 20:
                    settings["autoplace_controls"]["coal"]["size"] = 2
                self.assertFalse(self.world(admin, "preview", **request).get("cached"))
                self.assertEqual(identity, (work.stat().st_ino, payload.stat().st_ino))
                # A stale batch would have populated this original-terrain
                # image. Check the outcome without a wall-clock threshold.
                settings["autoplace_controls"]["coal"]["size"] = 1
                settings["seed"] = base + 4
                self.assertFalse(self.world(admin, "preview", **request).get("cached"))

    def test_preview_rules_reuse_only_terrain(self):
        self.stage_host(content=configured)
        admin = self.launch_host()
        self.world(admin, "discover")
        request = self.draft()
        first = self.world(admin, "preview", **request)
        request["rules"] = {"difficulty_settings": {"technology_price_multiplier": 5}}
        self.world(admin, "create", 409, preview=first["preview"], **request)
        second = self.world(admin, "preview", **request)
        self.assertTrue(second["cached"])
        request["draft"]["settings"]["peaceful_mode"] = True
        self.world(admin, "create", 409, preview=second["preview"], **request)
        third = self.world(admin, "preview", **request)
        self.assertTrue(third["cached"])
        self.assertEqual(third["image"], first["image"])
        request["draft"]["settings"]["autoplace_controls"]["coal"]["size"] = 2
        self.assertFalse(self.world(admin, "preview", **request).get("cached"))
        request["rules"]["difficulty_settings"]["technology_price_multiplier"] = -1
        self.world(admin, "preview", 400, **request)

    def test_preview_cancellation_before_admission(self):
        self.stage_host()
        admin = self.launch_host()
        other = self.admin()
        self.world(admin, "discover")
        self.world(admin, "preview", 400, draft="invalid", warm=True)
        request = self.draft()
        state = self.post(admin, "snapshot")
        cancel = dict(operation="cancel_preview", session_id=state["session_id"],
                      revision=state["status"]["revision"], render_id="delayed")
        self.assertTrue(self.post(admin, "world", **cancel)["cancelled"])
        self.assertTrue(self.post(admin, "world", **cancel)["cancelled"])
        result = self.world(admin, "preview", render_id="delayed", warm=True, **request)
        self.assertEqual(result, {"cancelled": True})
        self.post(admin, "world", 409, **cancel)
        self.world(admin, "cancel_preview", render_id="delayed")
        result = self.world(other, "preview", render_id="delayed", **request)
        self.assertTrue(result["preview"])
        self.assertFalse(result.get("cached"))
        self.assertTrue(self.world(admin, "preview", render_id="delayed", **request)["cached"])

    def test_preview_cancellation_is_scoped(self):
        self.stage_host(content=lambda game, mods: (mods / "hold-preview").touch())
        admin = self.launch_host()
        self.world(admin, "discover")
        other = self.admin()
        viewer = self.client()
        self.post(viewer, "view")
        state = self.post(admin, "snapshot")
        run = self.state / ".map-job-v1/work/run"
        with ThreadPoolExecutor(1) as pool:
            future = pool.submit(self.world, admin, "preview", warm=True, **self.draft())
            try:
                deadline = time.monotonic() + 10
                while not (run / "preview-started").exists():
                    self.assertLess(time.monotonic(), deadline)
                    time.sleep(.03)
                self.world(viewer, "cancel_preview", 403)
                self.world(other, "cancel_preview", 409)
                self.world(admin, "cancel_preview", 409, render_id="other-tab")
                self.assertFalse(future.done())
                self.post(admin, "world", operation="cancel_preview", session_id=state["session_id"],
                          revision=state["status"]["revision"])
                self.assertEqual(future.result(timeout=5), {"cancelled": True})
            finally:
                if run.exists():
                    (run / "finish-preview").touch()
        self.assertFalse(run.exists())
        self.assertFalse(self.post(admin, "snapshot")["status"]["pending"])
        self.world(admin, "cancel_preview", 409)
        self.assertFalse(self.world(admin, "discover").get("preview"))

    def test_preview_browser_keeps_render_during_rule_edit(self):
        self.stage_host(content=lambda game, mods: (mods / "hold-preview").touch())
        self.launch_host()
        run = self.state / ".map-job-v1/work/run"
        with sync_playwright() as p, p.chromium.launch(channel=os.getenv("TEST_CHROME_CHANNEL")) as browser:
            page = browser.new_page()
            page.set_default_timeout(12000)
            page.goto(self.base + "/play#server/" + self.a)
            sign_in(page)
            page.get_by_role("link", name="Saves & Backups").click()

            def preview(r):
                return r.url.endswith("/world") and r.request.post_data_json["operation"] == "preview"

            with page.expect_response(preview) as original:
                button(page, "+ New map").click()
                button(page, "Advanced").click()
                deadline = time.monotonic() + 10
                while not (run / "preview-started").exists():
                    self.assertLess(time.monotonic(), deadline)
                    page.wait_for_timeout(40)
                price = page.get_by_label("Technology price multiplier value")
                price.clear()
                expect(page.locator(".number-error")).to_be_visible()
                if run.exists():
                    (run / "finish-preview").touch()
            self.assertTrue(original.value.json().get("preview"))
            expect(button(page, "Create map")).to_be_disabled()
            with page.expect_response(preview) as updated:
                price.fill("5")
            self.assertTrue(updated.value.json()["cached"])
            expect(button(page, "Create map")).to_be_enabled()

    def test_preview_browser_cancels_obsolete_seed(self):
        self.stage_host(content=lambda game, mods: (mods / "hold-preview").touch())
        self.launch_host()
        run = self.state / ".map-job-v1/work/run"
        with sync_playwright() as p, p.chromium.launch(channel=os.getenv("TEST_CHROME_CHANNEL")) as browser:
            page = browser.new_page()
            page.set_default_timeout(12000)
            page.goto(self.base + "/play#server/" + self.a)
            sign_in(page)
            page.get_by_role("link", name="Saves & Backups").click()
            button(page, "+ New map").click()
            seed = page.get_by_label("Seed", exact=True)
            seed.wait_for()

            def wait_render():
                deadline = time.monotonic() + 10
                while not (run / "preview-started").is_file():
                    self.assertLess(time.monotonic(), deadline)
                    page.wait_for_timeout(40)
            try:
                wait_render()
                with page.expect_response(lambda r: r.url.endswith("/world") and
                                          r.request.post_data_json.get("operation") == "cancel_preview") as cancel:
                    seed.fill("1835")
                self.assertTrue(cancel.value.ok)
                deadline = time.monotonic() + 10
                while True:
                    self.assertLess(time.monotonic(), deadline)
                    settings = run / "map-gen-settings.json"
                    if (run / "preview-started").is_file() and settings.is_file():
                        try:
                            if json.loads(settings.read_bytes())["seed"] == 1835:
                                (run / "finish-preview").touch()
                                break
                        except FileNotFoundError:
                            pass
                    page.wait_for_timeout(40)
                expect(button(page, "Create map")).to_be_enabled()
                expect(seed).to_have_value("1835")
                expect(page.get_by_label("Recent seeds").locator("option")).to_have_count(2)
            finally:
                if run.exists():
                    (run / "finish-preview").touch()
