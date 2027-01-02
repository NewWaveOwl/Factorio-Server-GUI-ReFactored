"""Exercise managed worlds through a private dashboard with a scripted engine."""
import base64
import json
import os
import time
from concurrent.futures import ThreadPoolExecutor
from playwright.sync_api import expect, sync_playwright

from fixtures import SECRET
from worlds import preview_png


class ManagedWorlds:
    def world(self, client, op, expected=200, **fields):
        s = self.post(client, "snapshot")
        if op == "switch":
            fields.setdefault("previous", s["status"]["selected"])
        return self.post(client, "world", expected, session_id=s["session_id"],
                         revision=s["status"]["revision"], operation=op, **fields)

    def draft(self, name="Frontier"):
        settings = dict(seed=123, width=0, height=0, starting_area=1, peaceful_mode=False,
                        autoplace_controls={"coal": dict(size=1, frequency=1, richness=2)})
        return dict(name=name, draft=dict(planet="nauvis", settings=settings))

    def test_unnamed_spawn_preview(self):
        self.stage_host()
        admin = self.launch_host()
        self.world(admin, "discover")
        request = self.draft()
        name = request.pop("name")
        self.world(admin, "preview", 400, preset="unknown", **request)
        self.world(admin, "preview", 400, rules={"unknown": {"enabled": True}}, **request)
        preview = self.world(admin, "preview", **request)["preview"]
        self.world(admin, "create", 400, preview=preview, **request)
        request["draft"]["settings"]["seed"] += 1
        self.world(admin, "create", 409, name=name, preview=preview, **request)
        request["draft"]["settings"]["seed"] -= 1
        response = self.world(admin, "create", name=name, preview=preview, **request)
        self.assertEqual(response["created"], f"Map-{name}.zip")
        request.update(preset="trial", rules={"difficulty_settings": {"technology_price_multiplier": 2}})
        preview = self.world(admin, "preview", **request)["preview"]
        request["rules"]["difficulty_settings"]["technology_price_multiplier"] = 4
        self.world(admin, "create", 409, name="Other", preview=preview, **request)

    def test_preset_starting_area(self):
        self.stage_host()
        admin = self.launch_host()
        self.world(admin, "discover")
        request = self.draft()
        settings = request["draft"]["settings"]
        settings.update(starting_area=1 / 6, autoplace_controls={"coal": {"richness": 3}})
        self.world(admin, "preview", **request)
        settings["starting_area"] = 0.166
        self.world(admin, "preview", 400, **request)
        request.update(preset="trial")
        # Ignore stale client values for settings inherited from the installed preset.
        self.world(admin, "preview", **request)
        request.update(custom={"starting_area": True})
        self.world(admin, "preview", 400, **request)
        settings["starting_area"] = 1 / 6
        preview = self.world(admin, "preview", **request)["preview"]
        self.world(admin, "create", preview=preview, **request)

    def test_regenerate_world(self):
        self.stage_host()
        admin = self.launch_host()
        saves = self.state / "game/saves"
        original = (saves / "World.zip").read_bytes()
        request = dict(previous="World.zip", name="Fresh", seed_mode="same")
        self.world(admin, "regenerate", 409, **dict(request, previous="Map-Stale.zip"))
        self.world(admin, "regenerate", 400, **dict(request, seed_mode="guess"))
        self.world(admin, "regenerate", 400, **dict(request, name="../bad"))
        result = self.world(admin, "regenerate", **request)
        self.assertEqual(result["seed"], 314159)
        self.assertEqual(result["created"], "Map-Fresh.zip")
        created = saves / result["created"]
        self.assertNotEqual(created.read_bytes(), original)
        self.world(admin, "regenerate", 409, **request)
        self.host_control(admin, "start", "running")
        result = self.world(admin, "regenerate", **dict(request, seed_mode="new", name="Random"))
        self.assertNotEqual(result["seed"], 314159)
        self.assertTrue((saves / "Map-Random.zip").is_file())
        self.assertEqual(self.post(admin, "snapshot")["status"]["selected"], "World.zip")
        self.assertEqual((saves / "World.zip").read_bytes(), original)
        self.host_control(admin, "stop", "stopped")

    def test_world_selection(self):
        self.stage_host()
        admin = self.launch_host()
        guest = self.client()
        self.post(guest, "view")
        self.assertNotIn("worlds", self.post(guest, "snapshot"))
        self.world(guest, "discover", 403)
        self.post(admin, "world", 403, operation="discover", session_id="other")
        self.post(admin, "world", 409, operation="discover", revision="old",
                  session_id=self.post(admin, "snapshot")["session_id"])
        snap = self.post(admin, "snapshot")
        self.assertEqual(snap["worlds"]["choices"], ["World.zip"])
        self.assertEqual(len(snap["server"]["backups"]), 0)
        catalog = self.world(admin, "discover")["catalog"]
        self.assertEqual(catalog["planets"]["nauvis"], {"coal": True})
        self.world(admin, "preview", 400, **self.draft("../bad"))
        request = self.draft()
        self.world(admin, "create", 409, **request)
        preview = self.world(admin, "preview", **request)
        self.assertEqual(base64.b64decode(preview["image"].split(",")[1]), preview_png())
        self.world(admin, "create", 409, preview=preview["preview"], **self.draft("Other"))
        self.world(admin, "create", preview=preview["preview"], **request)
        self.world(admin, "preview", 409, **request)
        saves = self.state / "game/saves"
        original = (saves / "World.zip").read_bytes()
        generated = saves / "Map-Frontier.zip"
        self.assertNotEqual(generated.read_bytes(), original)
        self.world(admin, "switch", 409, name="../World.zip")
        self.world(admin, "switch", 409, name=generated.name, previous="Map-Stale.zip")
        self.world(admin, "switch", name=generated.name)
        self.assertEqual(next((self.state / "backups").glob("*.zip")).read_bytes(), original)
        self.stop()
        admin = self.launch_host()
        self.assertEqual(self.post(admin, "snapshot")["server"]["selected"], generated.name)
        self.host_control(admin, "start", "running")
        self.world(admin, "switch", 409, name="World.zip")
        self.host_control(admin, "backup", "running")
        self.assertIn(generated.read_bytes(), [f.read_bytes() for f in (self.state / "backups").glob("*.zip")])
        self.host_control(admin, "stop", "stopped")
        self.assertEqual((saves / "World.zip").read_bytes(), original)
        self.world(admin, "switch", name="World.zip")
        generated.write_bytes(b"damaged")
        self.world(admin, "switch", 400, name=generated.name)
        self.assertEqual(self.post(admin, "snapshot")["server"]["selected"], "World.zip")

    def test_world_failed_launch_allows_safe_rollback(self):
        self.stage_host()
        admin = self.launch_host()
        self.world(admin, "discover")
        request = self.draft()
        preview = self.world(admin, "preview", **request)
        name = self.world(admin, "create", preview=preview["preview"], **request)["created"]
        self.world(admin, "switch", name=name)
        game = self.state / "game"
        marker = game / ".runtime-owner"
        signal = game / "exit-fixture"
        signal.touch()
        snap = self.post(admin, "snapshot")
        self.post(admin, "control", 202, operation="start", session_id=snap["session_id"],
                  revision=snap["status"]["revision"])
        for _ in range(100):
            if self.post(admin, "snapshot")["status"]["state"] == "failed":
                break
            time.sleep(0.1)
        else:
            self.fail("fixture did not exit")
        self.assertFalse(marker.exists())
        signal.unlink()
        marker.touch()
        self.world(admin, "switch", 409, name="World.zip")
        marker.unlink()
        self.world(admin, "switch", name="World.zip")
        self.assertEqual(self.post(admin, "snapshot")["status"]["state"], "stopped")
        self.assertEqual(len(list((self.state / "backups").glob("*.zip"))), 2)
        self.host_control(admin, "start", "running")
        self.host_control(admin, "stop", "stopped")

    def test_map_cache_round_trip(self):
        self.stage_host()
        admin = self.launch_host()
        request = self.draft()
        cold = self.world(admin, "discover")
        self.assertFalse(cold.get("cached"))
        first = self.world(admin, "preview", **request)
        self.assertFalse(first.get("cached"))
        marker = self.state / ".preview-mods-v1/owner"
        previous = marker.read_bytes()
        self.stop()
        admin = self.launch_host()
        warm = self.world(admin, "discover")
        self.assertTrue(warm["cached"])
        self.assertEqual(cold["catalog"], warm["catalog"])
        image = self.world(admin, "preview", **request)
        self.assertTrue(image["cached"])
        self.assertEqual(image["image"], first["image"])
        self.assertNotEqual(image["preview"], first["preview"])
        other = self.admin()
        self.world(other, "create", 409, preview=image["preview"], **request)
        self.world(admin, "create", 409, preview=first["preview"], **request)
        self.world(admin, "create", 409, preview=image["preview"], **self.draft("Other"))
        # Terminating the manager can leave a private engine copy on disk.
        # The next actual render must replace it, never publish stale output.
        request["draft"]["settings"]["seed"] += 1
        self.assertFalse(self.world(admin, "preview", **request).get("cached"))
        self.assertNotEqual(marker.read_bytes(), previous)
        for seed in range(17):
            request["draft"]["settings"]["seed"] = seed
            self.world(admin, "preview", **request)
        cache = self.state / ".map-cache-v1"
        self.assertEqual(len(list(cache.glob("preview-*"))), 16)
        hit = self.world(admin, "preview", **request)
        self.assertTrue(hit["cached"])
        self.world(admin, "create", preview=hit["preview"], **request)

    def test_cache_corruption_and_changes(self):
        self.stage_host()
        admin = self.launch_host()
        source = self.state / "install/data/base/map.lua"
        source.write_bytes(b"-- one")
        self.world(admin, "discover")
        first = self.world(admin, "preview", **self.draft())
        cache = self.state / ".map-cache-v1"
        for file in cache.iterdir():
            blob = file.read_bytes()
            self.assertNotIn(first["preview"].encode(), blob)
            file.write_bytes(blob[:-8] + b"bad-data")
        self.assertFalse(self.world(admin, "discover").get("cached"))
        rebuilt = self.world(admin, "preview", **self.draft())
        self.assertFalse(rebuilt.get("cached"))
        self.assertTrue(self.world(admin, "preview", **self.draft()).get("cached"))
        stamp = source.stat()
        source.write_bytes(b"-- two")
        os.utime(source, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
        self.world(admin, "preview", 409, **self.draft())
        self.assertFalse(self.world(admin, "discover").get("cached"))
        self.assertFalse(self.world(admin, "preview", **self.draft()).get("cached"))
        (self.state / "game/mods/mod-settings.dat").write_bytes(b"changed")
        self.world(admin, "discover", 400)

    def test_cache_scopes_pack_and_settings(self):
        from dashboard_content import configured
        self.stage_host(content=configured)
        admin = self.launch_host()
        cfg = dict(new_server=True, pack={"base": "2.1.28"})
        self.world(admin, "discover", **cfg)
        self.world(admin, "preview", **cfg, **self.draft())
        overridden = dict(cfg, startup={"lab-toggle": False})
        self.assertFalse(self.world(admin, "discover", **overridden).get("cached"))
        self.assertFalse(self.world(admin, "preview", **overridden, **self.draft()).get("cached"))
        self.assertTrue(self.world(admin, "discover", **cfg)["cached"])
        self.assertTrue(self.world(admin, "preview", **cfg, **self.draft())["cached"])
        for _ in range(2):
            scenario = self.world(admin, "preview", scenario="base/versus", **cfg, **self.draft())
            self.assertFalse(scenario.get("cached"))
            self.assertIsNone(scenario["image"])

    def test_preview_rejects_changed_game_data(self):
        self.stage_host()
        admin = self.launch_host()
        data = self.state / "install/data/base"
        data.mkdir(exist_ok=True)
        prototype = data / "data.lua"
        for server in (False, True):
            prototype.write_bytes(b"-- old")
            stamp = prototype.stat()
            self.world(admin, "discover", new_server=server)
            request = dict(**self.draft(), new_server=server)
            preview = self.world(admin, "preview", **request)
            prototype.write_bytes(b"-- new")
            os.utime(prototype, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
            self.world(admin, "create", 409, preview=preview["preview"], **request)
            self.assertFalse((self.state / "game/saves/Map-Frontier.zip").exists())
            self.assertFalse((self.state / "servers").exists())

    def test_storage_failure_preserves_game_controls(self):
        self.stage_host()
        admin = self.launch_host()
        self.host_control(admin, "start", "running")
        backups = self.state / "backups"
        backups.rename(self.state / "offline")
        snap = self.post(admin, "snapshot")
        self.assertEqual(snap["storage_errors"], ["backups"])
        self.assertEqual(snap["server"]["backups"], [])
        self.assertEqual(snap["worlds"]["choices"], ["World.zip"])
        self.assertEqual(snap["status"]["state"], "running")
        self.host_control(admin, "stop", "stopped")
        (self.state / "offline").rename(backups)
        self.assertEqual(self.post(admin, "snapshot")["storage_errors"], [])

    def test_world_designer_browser(self):
        self.stage_host()
        self.launch_host()
        with sync_playwright() as runtime:
            for engine, width in [(runtime.chromium, 1360), (runtime.webkit, 390)]:
                with self.subTest(engine=engine.name):
                    browser = engine.launch()
                    try:
                        self.design_world(browser, width)
                    finally:
                        browser.close()

    def design_world(self, browser, width):
        page = browser.new_page(viewport={"width": width, "height": 900})
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.set_default_timeout(12000)
        page.goto(self.base + "/play")
        button = lambda name: page.get_by_role("button", name=name, exact=True)
        label = lambda name: page.get_by_label(name, exact=True)
        fit = lambda: self.assertTrue(page.evaluate("document.documentElement.scrollWidth <= innerWidth"))
        saves = page.get_by_role("link", name="Saves & Backups", exact=True)
        button("Open viewer").click()
        saves.click()
        self.assertEqual(button("+ New map").count(), 0)
        self.assertEqual(button("+ Create server").count(), 0)
        button("Sign out").click()
        label("Username").fill("owner")
        label("Password").fill(SECRET)
        button("Sign in").click()
        saves.click()
        requests = []

        creations = []

        def inspect_world(route):
            body = route.request.post_data_json
            if body.get("operation") == "create":
                server = body["new_server"]
                fields = ["Server name", "Game port", "Owner username"] if server else ["Map name", "Seed"]
                for field in fields + ["Auto-update"]:
                    expect(label(field)).to_be_disabled()
                if server:
                    expect(button("Back")).to_be_disabled()
                else:
                    self.assertEqual(body["draft"]["settings"]["autoplace_controls"],
                                     {"coal": {"richness": 1.074}})
                    self.assertEqual(body["draft"]["settings"]["starting_area"], 1.25)
                    self.assertEqual(body["rules"]["difficulty_settings"]["technology_price_multiplier"], 2)
                creations.append(server)
                return route.continue_()
            if body.get("operation") != "preview":
                return route.continue_()
            requests.append(body)
            response = route.fetch()
            if len(requests) == 1:
                # Simulate editing again after Factorio finished, before delivery.
                for seed in ["301", "302", "303"]:
                    label("Seed").fill(seed)
                self.assertTrue(button("Create map").is_disabled())
            route.fulfill(response=response)

        page.route("**/world", inspect_world)
        button("+ New map").click()
        planet = page.get_by_role("combobox", name="Planet", exact=True)
        planet.wait_for()
        # A spawn preview should arrive even without a map name or a button click.
        image = page.get_by_role("img", name="Generated terrain preview")
        image.wait_for()
        expect(planet).to_have_value("nauvis")
        expect(button("Create map")).to_be_enabled()
        self.assertEqual(len(requests), 2)
        self.assertEqual(requests[-1]["draft"]["settings"]["seed"], 303)
        self.assertNotIn("name", requests[-1])
        self.assertTrue(requests[-1]["warm"])
        button("Next seed").click()
        expect(label("Seed")).to_have_value("305")
        expect(button("Create map")).to_be_enabled()
        label("Recent seeds").select_option("303")
        expect(label("Seed")).to_have_value("303")
        expect(button("Create map")).to_be_enabled()
        fit()
        label("Map name").fill(f"Rail {width}")
        self.assertTrue(button("Create map").is_enabled())
        button("Close preview").click()
        expect(image).to_be_hidden()
        button("Show preview").click()
        button("Toggle map zoom").click()
        expect(button("Toggle map zoom")).to_have_attribute("aria-pressed", "true")
        planet.select_option("ice")
        button("Terrain").click()
        label("snow size value").fill("1.5")
        expect(label("snow size")).to_have_value("1.5")
        label("snow size").fill("2")
        expect(label("snow size value")).to_have_value("2")
        fit()
        self.assertEqual(label("snow richness").count(), 0)
        page.get_by_text("This planet supports preview only.").wait_for()
        self.assertTrue(button("Create map").is_disabled())
        planet.select_option("nauvis")
        page.get_by_role("combobox", name="Preset", exact=True).select_option("trial")
        button("Resources").click()
        self.assertAlmostEqual(float(label("coal frequency").input_value()), 0.5)
        self.assertAlmostEqual(float(label("coal size").input_value()), 2 ** 0.5)
        self.assertAlmostEqual(float(label("coal richness").input_value()), 2)
        label("coal richness").fill("1.7")
        field = label("coal richness value")
        expect(field).to_have_value("1.7")
        field.fill("7")
        expect(field).to_have_attribute("aria-invalid", "true")
        expect(button("Preview map")).to_be_disabled()
        expect(button("Create map")).to_be_disabled()
        field.clear()
        field.press_sequentially("1.074")
        expect(field).to_have_value("1.074")
        expect(label("coal richness")).to_have_value("1.074")
        fit()
        button("Enemies").click()
        self.assertAlmostEqual(float(label("Starting area").input_value()), 1 / 6)
        label("Starting area value").fill("1.25")
        expect(label("Starting area")).to_have_value("1.25")
        label("Peaceful mode").check()
        button("Advanced").click()
        expect(label("Technology price multiplier")).to_have_value("3")
        multiplier = label("Technology price multiplier value")
        multiplier.fill("2.5")
        expect(page.locator(".number-error")).to_contain_text("whole number")
        expect(button("Preview map")).to_be_disabled()
        multiplier.fill("2")
        expect(label("Technology price multiplier")).to_have_value("2")
        label("Width").fill("256")
        expect(button("Create map")).to_be_enabled(timeout=10000)
        self.assertEqual(requests[-1]["draft"]["settings"]["autoplace_controls"],
                         {"coal": {"richness": 1.074}})
        self.assertEqual(requests[-1]["draft"]["settings"]["starting_area"], 1.25)
        self.assertEqual(requests[-1]["rules"]["difficulty_settings"]["technology_price_multiplier"], 2)
        label("Auto-update").uncheck()
        page.get_by_role("img", name="Generated terrain preview").wait_for()
        expect(page.locator("img.map-image")).to_have_js_property("naturalWidth", 512)
        fit()
        button("Randomize").click()
        self.assertTrue(button("Create map").is_disabled())
        button("Preview map").click()
        button("Create map").click()
        page.get_by_role("button", name=f"Map-Rail {width}.zip", exact=False).click()
        button("Switch world").click()
        button("Back up & switch").click()
        page.locator(".inspector h3").filter(has_text=f"Map-Rail {width}.zip").wait_for()
        page.get_by_text("Active world", exact=True).wait_for()
        fit()
        if width == 1360:
            signal = self.state / "game/exit-fixture"
            signal.touch()
            button("Start").click()
            page.locator(".toolbar .status").filter(has_text="failed").wait_for()
            signal.unlink()
            page.get_by_role("button", name="World.zip", exact=False).click()
            button("Switch world").click()
            button("Back up & switch").click()
            page.locator(".toolbar .status").filter(has_text="stopped").wait_for()
            page.locator(".inspector h3").filter(has_text="World.zip").wait_for()
            page.get_by_text("Active world", exact=True).wait_for()
            label("Server").select_option("create-server")
            label("Server name").fill("Northern Rail")
            fit()
            button("Continue").click()
            button("Next").click()
            image.wait_for()
            planet.wait_for()
            button("Next").click()
            button("Back").click()
            expect(label("Server name")).to_have_value("Northern Rail")
            button("Next").click()
            label("Owner username").fill("railowner")
            label("Game password").fill("rail-player-secret")
            label("New password").fill(SECRET)
            label("Confirm password").fill(SECRET)
            memory = label("Memory (MiB)")
            custom = 0
            if memory.count():
                maximum = int(memory.get_attribute("max"))
                for lang, title, last in (("ru", "Память сервера", "Макс."), ("zh", "服务器内存", "最大"), ("en", "Server memory", "Max")):
                    page.locator("select.language").select_option(lang)
                    expect(page.locator(".ram-title h3")).to_have_text(title)
                    expect(page.locator(".ram-options button").last).to_have_text(last)
                    expect(page.locator("input[name=memory]")).to_have_value(str(maximum))
                expect(memory).to_have_value(str(maximum))
                for preset in label("Memory presets").get_by_role("button").all():
                    if preset.inner_text() != "Max":
                        self.assertLess(int(preset.inner_text().split()[0]) * 1024, maximum)
                if maximum > 1024:
                    button("1 GiB").click()
                    expect(memory).to_have_value("1024")
                    expect(button("1 GiB")).to_have_attribute("aria-pressed", "true")
                button("Max").click()
                expect(memory).to_have_value(str(maximum))
                for invalid in (256, maximum + 1):
                    memory.fill(str(invalid))
                    button("Review").click()
                    expect(memory).to_have_attribute("aria-invalid", "true")
                    expect(button("Review")).to_be_visible()
                custom = 1537 if maximum > 1537 else 512
                memory.fill(str(custom))
                if custom != maximum:
                    expect(label("Memory presets").locator('[aria-pressed=true]')).to_have_count(0)
                button("Review").click()
                expect(page.locator(".review")).to_contain_text(f"Memory {custom} MiB")
                button("Back").click()
                expect(memory).to_have_value(str(custom))
            else:
                expect(memory).to_have_count(0)
                expect(page.get_by_text("Memory is unlimited", exact=False)).to_be_visible()
            button("Review").click()
            expect(page.locator(".review")).to_contain_text("Northern Rail")
            self.assertNotIn(SECRET, page.locator(".review").inner_text())
            button("Create server").click()
            page.get_by_text("Server created.", exact=False).wait_for()
            receipt, = (self.state / "servers").glob("*/host.json")
            self.assertEqual(json.loads(receipt.read_text())["memory"], custom)
            label("Username").fill("railowner")
            label("Password").fill(SECRET)
            button("Sign in").click()
            page.locator("footer").filter(has_text="Northern Rail").wait_for()
            button("Start").wait_for()
            page.goto(f"{self.base}/play#server/{self.a}")
            expect(label("Server")).to_have_value(self.a)
            expect(page.get_by_role("group", name="Game controls")).to_have_count(0)
            expect(button("Sign in")).to_be_visible()
        self.assertEqual(creations, [False, True] if width == 1360 else [False])
        self.assertFalse(errors, errors)

    def child_request(self, admin, name="Another", **options):
        self.world(admin, "discover", new_server=True, **options)
        req = dict(**self.draft(name), new_server=True, **options)
        preview = self.world(admin, "preview", **req)
        info = self.post(admin, "snapshot")["worlds"]
        req.update(preview=preview["preview"], username="second", password=SECRET,
                   confirm=SECRET, game_password="private-game", players=8, memory=0, port=info["next_port"])
        return req

    def test_child_rejects_mod_changes_during_install_copy(self):
        self.stage_host()
        # Leave enough work in the installation copy for the writer to run
        # even with a small scripted executable on a cached filesystem.
        (self.state / "install/padding").write_bytes(bytes(2 * 1024 * 1024))
        admin = self.launch_host()
        children = self.state / "servers"
        mods = self.state / "game/mods"
        before = admin.get(self.base + "/api/v1/servers", timeout=5).json()["servers"]
        for name, change in [
            ("mod-settings.dat", b"changed startup settings"),
            ("mod-list.json", b'{"mods":[{"name":"base","enabled":false}]}'),
            ("mod-list.json", None),
        ]:
            with self.subTest(name=name, removed=change is None):
                path = mods / name
                original = path.read_bytes() if path.exists() else None
                request = self.child_request(admin)
                try:
                    self.change_pack_during_copy(admin, request, children, path, change)
                finally:
                    if original is None:
                        path.unlink(missing_ok=True)
                    else:
                        path.write_bytes(original)
                self.assertEqual(list(children.iterdir()), [])
                self.assertEqual(admin.get(self.base + "/api/v1/servers", timeout=5).json()["servers"], before)
                self.assertEqual(self.post(admin, "snapshot")["worlds"]["next_port"], request["port"])

    def change_pack_during_copy(self, admin, request, children, path, change):
        with ThreadPoolExecutor(1) as pool:
            result = pool.submit(self.world, admin, "create", 409, **request)
            deadline = time.monotonic() + 15
            while not any(children.glob("*/install")):
                self.assertFalse(result.done(), "missed the child installation copy")
                self.assertLess(time.monotonic(), deadline)
                time.sleep(0.001)
            if change is None:
                path.unlink()
            else:
                path.write_bytes(change)
            result.result()

    def test_damaged_child_isolated_until_repaired(self):
        self.stage_host()
        admin = self.launch_host()
        request = self.child_request(admin)
        child = self.world(admin, "create", **request)["instance"]
        sibling = self.world(admin, "create", **self.child_request(admin, "Sibling"))["instance"]
        self.stop()
        save = self.state / "servers" / child / "game/saves/World.zip"
        save.rename(save.with_suffix(".missing"))
        admin = self.launch_host()
        self.host_control(admin, "start", "running")
        self.host_control(admin, "stop", "stopped")
        self.assertNotEqual(self.post(admin, "snapshot")["worlds"]["next_port"], request["port"])
        healthy = self.client()
        self.post(healthy, "login", server=sibling, username="second", password=SECRET)
        self.assertEqual(self.post(healthy, "snapshot", server=sibling)["worlds"]["choices"], ["World.zip"])
        other = self.client()
        self.post(other, "login", server=child, username="second", password=SECRET)
        snap = self.post(other, "snapshot", server=child)
        self.assertTrue(snap["status"]["recovery_required"])
        self.assertEqual(snap["status"]["state"], "unavailable")
        self.assertNotIn("worlds", snap)
        self.post(other, "control", 403, server=child, operation="start", session_id=snap["session_id"])
        self.post(other, "world", 403, server=child, operation="discover", session_id=snap["session_id"])
        with sync_playwright() as runtime:
            browser = runtime.chromium.launch()
            try:
                page = browser.new_page()
                page.set_default_timeout(12000)
                page.goto(self.base + "/play")
                page.get_by_label("Server", exact=True).select_option(child)
                page.get_by_label("Username", exact=True).fill("second")
                page.get_by_label("Password", exact=True).fill(SECRET)
                page.get_by_role("button", name="Sign in", exact=True).click()
                page.get_by_text("Server unavailable.", exact=False).wait_for()
                self.assertEqual(page.get_by_role("button", name="Start", exact=True).count(), 0)
            finally:
                browser.close()
        self.stop()
        save.with_suffix(".missing").rename(save)
        self.launch_host()
        other = self.client()
        self.post(other, "login", server=child, username="second", password=SECRET)
        self.assertEqual(self.post(other, "snapshot", server=child)["status"]["state"], "stopped")

    def test_create_managed_server(self):
        self.stage_host()
        admin = self.launch_host()
        req = self.child_request(admin)
        info = self.post(admin, "snapshot")["worlds"]
        limits = info["memory"]
        if limits["supported"]:
            self.assertGreater(limits["total_mib"], limits["max_mib"])
            self.assertGreaterEqual(limits["max_mib"], 512)
            self.world(admin, "create", 400, **dict(req, memory=limits["max_mib"] + 1))
        else:
            self.world(admin, "create", 400, **dict(req, memory=512))
        self.world(admin, "create", 400, **dict(req, memory=256))
        self.world(admin, "create", 400, **dict(req, memory=1048577))
        self.world(admin, "create", 400, **dict(req, port=int(info["address"].rsplit(":", 1)[1])))
        self.assertFalse((self.state / "servers").exists())
        new = self.world(admin, "create", **req)["instance"]
        receipt = json.loads((self.state / "servers" / new / "host.json").read_text())
        self.assertEqual(receipt["memory"], limits["max_mib"])
        self.assertNotEqual(self.post(admin, "snapshot")["worlds"]["next_port"], req["port"])
        duplicate = self.world(admin, "preview", **self.draft("Another"), new_server=True)
        self.world(admin, "create", 409, **dict(req, preview=duplicate["preview"]))
        self.assertEqual([p.name for p in (self.state / "servers").iterdir()], [new])
        self.assertNotEqual(new, self.a)
        self.post(admin, "snapshot", 403, server=new)
        other = self.client()
        self.post(other, "login", server=new, username="second", password=SECRET)
        snap = self.post(other, "snapshot", server=new)
        self.assertEqual(snap["role"], "owner")
        self.assertFalse(snap["worlds"]["primary"])
        self.assertEqual(snap["server"]["name"], "Another")
        self.assertNotIn("private-game", str(snap))
        self.assertEqual(snap["status"]["state"], "stopped")
        self.stop()
        self.launch_host()
        other = self.client()
        self.post(other, "login", server=new, username="second", password=SECRET)
        initial = (self.state / "game/saves/World.zip").read_bytes()
        self.a = new
        self.host_control(other, "start", "running")
        self.host_control(other, "stop", "stopped")
        self.assertEqual((self.state / "game/saves/World.zip").read_bytes(), initial)
        self.assertTrue((self.state / "servers" / new / "game/saves/World.zip").is_file())
