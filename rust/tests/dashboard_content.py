"""Installed packages, new-server drafts and per-instance game invitations."""
import json
import shutil
import time
import zipfile

from playwright.sync_api import expect, sync_playwright

from compatibility import fingerprint
from dashboard_recovery import button, sign_in
from fixtures import SECRET, write_json
from worlds import preview_png


def installed(game, mods):
    write_json(game / "data/orbits/info.json", dict(name="orbits", version="2.1.28",
                                                   dependencies=["base"]))
    for version in ("2.0.0", "1.0.0"):
        with zipfile.ZipFile(mods / f"library_{version}.zip", "w") as out:
            out.writestr(f"library_{version}/info.json", json.dumps(
                dict(name="library", version=version, title="Shared library")))
            out.writestr(f"library_{version}/thumbnail.png", preview_png())
    for name, deps in [("frontier", ["library >= 2.0.0", "! orbits"]),
                       ("broken", ["missing"]), ("cycle-a", ["cycle-b"]), ("cycle-b", ["cycle-a"])]:
        write_json(mods / name / "info.json", dict(name=name, version="1.0.0", author="Pilot",
                                                   factorio_version="2.1", dependencies=deps))
    write_json(mods / "mod-list.json", dict(custom=7, mods=[
        dict(name="base", enabled=True), dict(name="orbits", enabled=False),
        dict(name="gone", enabled=False, custom=9)]))
    (mods / "mod-settings.dat").write_bytes(b"startup")


def configured(game, mods):
    installed(game, mods)
    (mods / "mod-settings.dat").unlink()
    write_json(mods / "settings.json", {"bool-setting": {
        "lab-toggle": dict(type="bool-setting", name="lab-toggle", setting_type="startup", default_value=True)
    }})
    for name, multi in [("versus", True), ("solo", False)]:
        path = game / "data/base/scenarios" / name
        write_json(path / "description.json", {"multiplayer-compatible": multi})
        (path / "control.lua").touch()


def enabled(game, mods):
    installed(game, mods)
    write_json(mods / "mod-list.json", dict(custom=7, mods=[
        dict(name="base", enabled=True), dict(name="orbits", enabled=True),
        dict(name="gone", enabled=False, custom=9)]))


class Content:
    def mod_fingerprint(self, client, server=None):
        session = self.post(client, "snapshot", server=server)["session_id"]
        return self.post(client, "pack", server=server, session_id=session,
                         operation="current")["mod_fingerprint"]

    def test_stale_mod_review(self):
        def both(game, mods):
            enabled(game, mods)
            listing = mods / "mod-list.json"
            data = json.loads(listing.read_bytes())
            data["mods"].append(dict(name="library", enabled=True, version="1.0.0"))
            write_json(listing, data)

        self.stage_host(content=both)
        other = self.launch_host()
        listing = self.state / "game/mods/mod-list.json"
        common = dict(previous="World.zip", confirm=True)
        base = {"base": "2.1.28"}
        first = dict(common, mod_fingerprint=self.mod_fingerprint(other))
        self.world(other, "disable-mods", **first, pack=dict(base, orbits="2.1.28"))
        restore = dict(common, mod_fingerprint=self.mod_fingerprint(other))
        self.world(other, "restore-mods", 409, **common)
        with sync_playwright() as p, p.chromium.launch() as browser:
            page = browser.new_page()
            page.set_default_timeout(15000)
            page.goto(self.base + "/play#server/" + self.a)
            sign_in(page)
            page.get_by_role("link", name="Mods", exact=True).click()
            page.get_by_label("Enable orbits", exact=True).click()
            button(page, "Review removals").click()
            confirm = button(page, "Back up & disable mods")
            expect(confirm).to_be_enabled()
            self.world(other, "restore-mods", **restore)
            original = listing.read_bytes()
            # Use a fresh activity revision to isolate the mod check from job locking.
            self.world(other, "disable-mods", 409, **restore, pack=base)
            self.assertEqual(listing.read_bytes(), original)
            with page.expect_response(lambda r: r.url.endswith("/world")) as response:
                confirm.click()
            self.assertEqual(response.value.status, 409)
            self.assertEqual(response.value.request.post_data_json["mod_fingerprint"],
                             restore["mod_fingerprint"])
            self.assertEqual(listing.read_bytes(), original)

        # Same remaining pins, different rollback target. An old restore must fail.
        self.world(other, "disable-mods", **first, pack=base)
        stale = dict(common, mod_fingerprint=self.mod_fingerprint(other))
        self.world(other, "restore-mods", **stale)
        self.world(other, "disable-mods", **first, pack=dict(base, orbits="2.1.28"))
        self.world(other, "disable-mods", **restore, pack=base)
        changed = listing.read_bytes()
        self.world(other, "restore-mods", 409, **stale)
        self.assertEqual(listing.read_bytes(), changed)
        self.world(other, "restore-mods", **common, mod_fingerprint=self.mod_fingerprint(other))
        self.assertEqual(self.post(other, "snapshot")["server"]["mods"], dict(base, orbits="2.1.28"))

    def test_child_undo_pinned_removal(self):
        self.stage_host(content=installed)
        admin = self.launch_host()
        pins = dict(base="2.1.28", library="1.0.0")
        child = self.world(admin, "create", **self.child_request(admin, pack=pins))["instance"]
        mods = self.state / "servers" / child / "game/mods"
        self.assertEqual(sorted(p.name for p in mods.glob("library_*.zip")),
                         ["library_1.0.0.zip", "library_2.0.0.zip"])
        with sync_playwright() as p, p.chromium.launch() as browser:
            page = browser.new_page()
            page.set_default_timeout(15000)
            page.goto(self.base + "/play#server/" + child)
            sign_in(page, "second")
            page.get_by_role("link", name="Mods", exact=True).click()
            toggle = page.get_by_label("Enable library", exact=True)
            expect(toggle).to_be_checked()
            toggle.click()
            expect(toggle).not_to_be_checked()
            expect(button(page, "Review removals")).to_be_enabled()
            with page.expect_response(lambda r: r.url.endswith("/pack")) as response:
                toggle.click()
            self.assertEqual(response.value.request.post_data_json["version"], "1.0.0")
            expect(toggle).to_be_checked()
            expect(button(page, "Review removals")).to_be_disabled()
            expect(page.get_by_label("Mod version")).to_have_value("1.0.0")

    def test_world_maintenance_ui(self):
        self.stage_host(content=enabled)
        self.launch_host()
        with sync_playwright() as p:
            browser = p.chromium.launch()
            try:
                page = browser.new_page()
                page.set_default_timeout(15000)
                page.goto(self.base + "/play#server/" + self.a)
                sign_in(page)
                page.get_by_role("link", name="Saves & Backups", exact=True).click()
                button(page, "Regenerate world").click()
                page.get_by_label("New world name").fill("Fresh")
                page.get_by_label("Map seed").select_option("same")
                button(page, "Create fresh world").click()
                page.get_by_text("Map-Fresh.zip", exact=True).first.wait_for()
                page.get_by_role("link", name="Mods", exact=True).click()
                page.get_by_label("Enable orbits", exact=True).click()
                button(page, "Review removals").click()
                button(page, "Back up & disable mods").click()
                button(page, "Review previous mod list").click()
                button(page, "Back up & restore mods").click()
                expect(page.get_by_label("Enable orbits", exact=True)).to_be_checked()
            finally:
                browser.close()

    def test_disable_restore(self):
        self.stage_host(content=enabled)
        admin = self.launch_host()
        mods = self.state / "game/mods"
        listing = mods / "mod-list.json"
        original = listing.read_bytes()
        save = self.state / "game/saves/World.zip"
        fields = dict(previous="World.zip", confirm=True, mod_fingerprint=self.mod_fingerprint(admin), pack={"base": "2.1.28"})
        self.world(admin, "disable-mods", 409, **dict(fields, mod_fingerprint=None))
        self.world(admin, "disable-mods", 409, **dict(fields, previous="Old.zip"))
        self.world(admin, "disable-mods", 409, **dict(fields, confirm=False))
        self.world(admin, "disable-mods", 400, **dict(fields, pack={}))
        self.assertEqual(listing.read_bytes(), original)
        self.host_control(admin, "start", "running")
        self.world(admin, "disable-mods", 409, **fields)
        self.host_control(admin, "stop", "stopped")
        before = save.read_bytes()
        result = self.world(admin, "disable-mods", **fields)
        self.assertEqual(result["disabled"], ["orbits"])
        changed = json.loads(listing.read_bytes())
        self.assertEqual(changed["custom"], 7)
        self.assertFalse(changed["mods"][1]["enabled"])
        self.assertEqual(changed["mods"][2]["custom"], 9)
        self.assertEqual(save.read_bytes(), before)
        self.assertIn(before, [p.read_bytes() for p in (self.state / "backups").glob("*.zip")])
        self.stop()
        admin = self.launch_host()
        self.assertTrue(self.post(admin, "snapshot")["server"]["can_restore"])
        self.world(admin, "restore-mods", previous="World.zip", confirm=True,
                   mod_fingerprint=self.mod_fingerprint(admin))
        self.assertEqual(listing.read_bytes(), original)
        self.assertEqual((mods / "mod-settings.dat").read_bytes(), b"startup")
        self.assertEqual(save.read_bytes(), before)

    def test_scenario_and_settings(self):
        self.stage_host(content=configured)
        admin = self.launch_host()
        config = dict(pack={"base": "2.1.28"}, new_server=True)
        catalog = self.world(admin, "discover", **config)["catalog"]
        self.assertEqual({row["id"] for row in catalog["scenarios"]}, {"base/solo", "base/versus"})
        self.assertTrue(catalog["startup"][0]["value"])
        for name in ["base/solo", "../versus", "base/nope"]:
            self.world(admin, "preview", 400, scenario=name, **self.draft(), **config)
        for invalid in [{"unknown": 1}, {"lab-toggle": "false"}]:
            self.world(admin, "discover", 400, startup=invalid, **config)
        startup = {"lab-toggle": False}
        options = dict(pack=config["pack"], scenario="base/versus", startup=startup)
        req = self.child_request(admin, **options)
        self.world(admin, "create", 409, **dict(req, scenario=""))
        instance = self.world(admin, "create", **req)["instance"]
        folder = self.state / "servers" / instance / "game/mods"
        self.assertIn(b"lab-toggle", (folder / "mod-settings.dat").read_bytes())
        self.assertFalse((self.state / "game/mods/mod-settings.dat").exists())

    def test_host_monitor(self):
        import telemetry
        self.stage_host()
        admin = self.launch_host()
        self.host_control(admin, "start", "running")
        try:
            folder = self.state / "game/script-output"
            folder.mkdir(exist_ok=True)
            for tick in [600, 1200]:
                telemetry.publish(folder, tick, tick)
                for _ in range(55):
                    status = self.post(admin, "snapshot")["status"]
                    if status.get("telemetry", {}).get("tick") == tick:
                        break
                    time.sleep(.1)
                else:
                    self.fail("no fresh host telemetry")
            self.assertEqual(status["players"], 0)
            self.assertGreater(status["memory_mib"], 0)
            self.assertGreaterEqual(status["cpu_percent"], 0)
            self.assertGreater(status["uptime_seconds"], 0)
            self.assertGreater(status["ups"], 0)
            self.assertEqual(status["telemetry"]["ticks"], [600, 1200])
            flow = status["telemetry"]["areas"][0]["flows"][0]
            self.assertEqual(flow["rates"], [[3600, 0]])
            time.sleep(6.1)
            status = self.post(admin, "snapshot")["status"]
            self.assertNotIn("ups", status)
            self.assertEqual(status["players"], 0)
        finally:
            self.host_control(admin, "stop", "stopped")
        self.assertNotIn("cpu_percent", self.post(admin, "snapshot")["status"])

    def test_host_restart_excludes_final_heartbeat(self):
        import telemetry
        self.stage_host()
        admin = self.launch_host()
        game = self.state / "game"
        folder = game / "script-output"
        folder.mkdir(exist_ok=True)
        telemetry.publish(game, 1200, 20)
        (game / "fsm-telemetry.json").rename(game / "final-heartbeat")

        def wait_for(field):
            for _ in range(60):
                status = self.post(admin, "snapshot")["status"]
                if field in status:
                    return status
                time.sleep(.1)
            self.fail(f"No {field} reading")

        self.host_control(admin, "start", "running")
        try:
            telemetry.publish(folder, 600, 10)
            old = wait_for("telemetry")["telemetry"]
            self.host_control(admin, "restart", "running")
            self.assertEqual(json.loads((folder / "fsm-telemetry.json").read_bytes())["tick"], 1200)
            self.assertNotIn("telemetry", wait_for("players"))
            telemetry.publish(folder, 600, 4)
            new = wait_for("telemetry")["telemetry"]
            self.assertGreater(new["generation"], old["generation"])
            self.assertEqual(new["ticks"], [600])
            self.assertEqual(new["areas"][0]["flows"][0]["rates"], [])
        finally:
            self.host_control(admin, "stop", "stopped")

    def test_host_delayed_process_readings_expire(self):
        self.stage_host()
        admin = self.launch_host()
        with sync_playwright() as p:
            browser = p.chromium.launch()
            page = browser.new_page()
            page.add_init_script("""
                window.WebSocket = class extends WebSocket {
                    constructor(url) {
                        super(url);
                        this.addEventListener("message", e => {
                            if (!e.isTrusted) return;
                            if (window.held) return e.stopImmediatePropagation();
                            if (JSON.parse(e.data).status?.cpu_percent == null) return;
                            window.held = performance.now();
                            e.stopImmediatePropagation();
                            setTimeout(() => this.dispatchEvent(
                                new MessageEvent("message", {data:e.data})), 3900);
                        });
                    }
                };
            """)
            self.host_control(admin, "start", "running")
            try:
                page.goto(self.base + "/play")
                button(page, "Open viewer").click()
                for _ in range(120):
                    if page.evaluate("window.held"):
                        break
                    page.wait_for_timeout(100)
                self.assertTrue(page.evaluate("window.held"))
            finally:
                self.host_control(admin, "stop", "stopped")
            # The delayed message resets the socket timeout at 3.9 s. The
            # original status must expire before the socket reconnects at 10.4 s.
            page.wait_for_timeout(max(0, 7300 - page.evaluate("performance.now() - window.held")))
            self.assertNotIn("Running", page.locator(".toolbar .status").inner_text())
            self.assertEqual(page.locator(".monitor-line").count(), 0)
            self.assertGreaterEqual(page.locator(".metrics").inner_text().count("—"), 4)
            browser.close()

    def test_wizard_retries_port_without_changing_map(self):
        self.stage_host(content=configured)
        admin = self.launch_host()
        first = self.child_request(admin)
        self.world(admin, "create", **first)
        with sync_playwright() as p:
            browser = p.chromium.launch()
            page = browser.new_page()
            page.set_default_timeout(12000)
            page.goto(self.base + "/play#server/" + self.a)
            sign_in(page)

            def label(name):
                return page.get_by_label(name, exact=True)

            def click(name):
                button(page, name).click()

            label("Server").select_option("create-server")
            label("Server name").fill("Second Rail")
            click("Continue")
            click("Manage mods & DLC")
            click("Confirm selection")
            click("Next")
            label("Seed").fill("321987")
            image = page.get_by_role("img", name="Generated terrain preview")
            image.wait_for()
            click("Back")
            click("Manage mods & DLC")
            click("Confirm selection")
            click("Next")
            image.wait_for()
            expect(label("Seed")).to_have_value("321987")
            click("Next")
            label("Game port").fill(str(first["port"]))
            label("Owner username").fill("railowner")
            label("Game password").fill("rail-player-secret")
            label("New password").fill(SECRET)
            label("Confirm password").fill(SECRET)
            click("Review")
            tokens = []

            def capture(request):
                if request.url.endswith("/world") and request.post_data_json["operation"] == "create":
                    tokens.append(request.post_data_json["preview"])

            page.on("request", capture)
            click("Create server")
            page.get_by_text("Game port already in use", exact=False).wait_for()
            click("Back")
            label("Game port").fill(str(first["port"] + 1))
            click("Review")
            expect(page.locator(".review")).to_contain_text("321987")
            click("Create server")
            page.get_by_text("Server created.", exact=False).wait_for()
            self.assertEqual(len(tokens), 2)
            self.assertEqual(tokens[0], tokens[1])
            browser.close()

    def test_unrelated_portal_download_keeps_preview(self):
        self.stage_host(content=installed)
        admin = self.launch_host()
        session = self.post(admin, "snapshot")["session_id"]
        cache = self.state / "portal-cache"
        pack = dict(base="2.1.28", library="2.0.0")
        request = self.child_request(admin, pack=pack)

        def versions():
            response = self.post(admin, "pack", operation="current", inventory=True, session_id=session)
            return {row["version"] for row in response["items"] if row["name"] == "library"}

        self.assertNotIn("3.0.0", versions())
        cache.mkdir()
        for name in ("library", "unused"):
            with zipfile.ZipFile(cache / f"{name}_3.0.0.zip", "w") as out:
                out.writestr(f"{name}_3.0.0/info.json", json.dumps(dict(name=name, version="3.0.0")))
        self.assertIn("3.0.0", versions())
        # Force regeneration from source, including the disabled mod list.
        shutil.rmtree(self.state / ".selected-mods-v1/selected-mods")
        child = self.world(admin, "create", **request)["instance"]
        mods = self.state / "servers" / child / "game/mods"
        self.assertFalse(list(mods.glob("*_3.0.0.zip")))
        self.assertNotIn("unused", (mods / "mod-list.json").read_text())
        self.assertTrue(self.world(admin, "discover", new_server=True, pack=pack)["cached"])
        self.assertTrue(self.world(admin, "preview", new_server=True, pack=pack, **self.draft())["cached"])

    def test_selected_portal_version_controls_preview(self):
        self.stage_host(content=installed)
        admin = self.launch_host()
        cache = self.state / "portal-cache"
        cache.mkdir()
        pack = dict(base="2.1.28", library="3.0.0")

        def stage(version, payload):
            with zipfile.ZipFile(cache / f"library_{version}.zip", "w") as out:
                out.writestr(f"library_{version}/info.json", json.dumps(dict(name="library", version=version)))
                out.writestr(f"library_{version}/data.lua", payload)

        stage("3.0.0", "old")
        req = self.child_request(admin, pack=pack)
        stage("4.0.0", "unused")
        self.assertTrue(self.world(admin, "preview", new_server=True, pack=pack, **self.draft())["cached"])
        req = self.child_request(admin, pack=pack)
        stage("3.0.0", "new")
        self.world(admin, "create", 409, **req)
        self.assertFalse(self.world(admin, "discover", new_server=True, pack=pack).get("cached"))
        req = self.child_request(admin, pack=pack)
        (cache / "library_3.0.0.zip").unlink()
        self.world(admin, "create", 409, **req)

    def test_staged_portal_version(self):
        self.stage_host(content=installed)
        cache = self.state / "portal-cache"
        cache.mkdir()
        with zipfile.ZipFile(cache / "library_2.10.0.zip", "w") as out:
            out.writestr("library_2.10.0/info.json", json.dumps(dict(name="library", version="2.10.0")))
        admin = self.launch_host()
        guest = self.client()
        self.post(guest, "view")
        self.post(guest, "portal", 403, operation="updates",
                  session_id=self.post(guest, "snapshot")["session_id"])
        self.post(admin, "portal", 403, operation="download", name="library", version="2.10.0",
                  session_id=self.post(admin, "snapshot")["session_id"])
        pins = dict(base="2.1.28", library="2.10.0")
        child = self.world(admin, "create", **self.child_request(admin, pack=pins))["instance"]
        self.assertTrue((self.state / "servers" / child / "game/mods/library_2.10.0.zip").is_file())
        self.assertFalse((self.state / "game/mods/library_2.10.0.zip").exists())
    def test_pack_plan(self):
        self.stage_host(content=installed)
        admin = self.launch_host()
        snap = self.post(admin, "snapshot")
        self.assertNotIn("join_address", snap["server"])
        guest = self.client()
        self.post(guest, "view")
        self.post(guest, "pack", 403, operation="current", session_id=self.post(guest, "snapshot")["session_id"])

        def plan(operation, expected=200, **params):
            return self.post(admin, "pack", expected, operation=operation,
                             session_id=snap["session_id"], **params)

        info = plan("current", inventory=True)
        self.assertEqual(info["version"], "2.1.28")
        self.assertTrue(next(r for r in info["items"] if r["name"] == "library")["thumbnail"])
        self.assertEqual({r["name"] for r in info["items"] if r["bundled"]}, {"base", "orbits"})
        base = info["pack"]
        self.assertEqual(base, {"base": "2.1.28"})
        plan("disable", 400, pack=base, name="base")
        plan("inspect", 400, pack={"base": "9.0.0"})
        plan("inspect", 400, pack=dict(base, missing="1.0.0"))
        enabled = plan("enable", pack=base, name="frontier", version="1.0.0")
        self.assertFalse(enabled["issues"])
        pins = enabled["pack"]
        self.assertEqual(pins, dict(base, frontier="1.0.0", library="2.0.0"))
        self.assertEqual(plan("disable", pack=pins, name="library")["pack"], base)
        conflict = plan("enable", pack=pins, name="orbits", version="2.1.28")
        self.assertIn("conflicts", str(conflict["issues"]))
        self.assertTrue(plan("enable", pack=base, name="cycle-a", version="1.0.0")["issues"])
        self.assertTrue(plan("all")["issues"])
        self.world(admin, "discover", 403, pack=pins)
        self.world(admin, "discover", 400, new_server=True, pack=conflict["pack"])

    def test_selected_pack_publication(self):
        self.stage_host(content=installed)
        self.host.extend(["--activate", "127.0.0.1:34197"])
        admin = self.launch_host()
        parent = self.state / "game/mods"
        before = fingerprint(parent)
        self.assertEqual(self.post(admin, "snapshot")["server"]["join_address"], "127.0.0.1:34197")
        pins = dict(base="2.1.28", frontier="1.0.0", library="2.0.0")
        req = self.child_request(admin, pack=pins)
        self.world(admin, "create", 409, **dict(req, pack={"base": "2.1.28"}))
        req = self.child_request(admin, pack=pins)
        child = self.world(admin, "create", **req)["instance"]
        mods = self.state / "servers" / child / "game/mods"
        after = json.loads((mods / "mod-list.json").read_bytes())
        self.assertEqual(after["custom"], 7)
        self.assertIn(dict(name="gone", enabled=False, custom=9), after["mods"])
        self.assertEqual({r["name"]: r["version"] for r in after["mods"] if r["enabled"]}, pins)
        self.assertEqual((mods / "mod-settings.dat").read_bytes(), b"startup")
        self.assertEqual(before, fingerprint(parent))
        other = self.client()
        self.post(other, "login", server=child, username="second", password=SECRET)
        server = self.post(other, "snapshot", server=child)["server"]
        self.assertEqual(server["join_address"], f"127.0.0.1:{req['port']}")
        self.assertEqual(server["mods"], pins)
        snap = self.post(other, "snapshot", server=child)
        self.post(other, "world", server=child, operation="disable-mods",
                  previous=snap["status"]["selected"], session_id=snap["session_id"],
                  mod_fingerprint=self.mod_fingerprint(other, child),
                  revision=snap["status"]["revision"], confirm=True, pack={"base": "2.1.28"})
        self.assertEqual(self.post(other, "snapshot", server=child)["server"]["mods"], {"base": "2.1.28"})
        self.assertEqual(before, fingerprint(parent))

    def test_scenario_after_invalid_freeplay(self):
        self.stage_host(content=configured)
        self.launch_host()
        with sync_playwright() as p, p.chromium.launch() as browser:
            page = browser.new_page()
            page.set_default_timeout(12000)
            page.goto(self.base + "/play")
            sign_in(page)
            label = lambda name: page.get_by_label(name, exact=True)
            label("Server").select_option("create-server")
            label("Server name").fill("Scenario Rail")
            button(page, "Continue").click()
            button(page, "Next").click()
            label("coal richness value").fill("8")
            expect(button(page, "Next")).to_be_disabled()
            button(page, "Back").click()
            button(page, "Back").click()
            button(page, "versus").click()
            button(page, "Continue").click()
            button(page, "Next").click()
            page.get_by_text("Scenario save verified").wait_for()
            button(page, "Verify scenario").click()
            button(page, "Next").click()
            label("Owner username").fill("railowner")
            label("Game password").fill("rail-player-secret")
            label("New password").fill(SECRET)
            label("Confirm password").fill(SECRET)
            button(page, "Review").click()
            button(page, "Create server").click()
            page.get_by_text("Server created.", exact=False).wait_for()

    def test_mod_preset_native_validation(self):
        def extra(game, mods):
            catalog = json.loads((mods / "catalog.json").read_bytes())
            preset = catalog["map-gen-presets"]["default"]["trial"]
            preset["basic_settings"]["autoplace_controls"]["coal"]["richness"] = 6.6666667
            write_json(mods / "catalog.json", catalog)

        self.stage_host(content=extra)
        self.launch_host()
        with sync_playwright() as p:
            for engine in (p.chromium, p.webkit):
                with self.subTest(engine=engine.name), engine.launch() as browser:
                    page = browser.new_page()
                    page.set_default_timeout(12000)
                    page.goto(self.base + "/play")
                    sign_in(page)
                    page.get_by_role("link", name="Saves & Backups", exact=True).click()
                    button(page, "+ New map").click()
                    name = "Rich " + engine.name
                    page.get_by_label("Map name", exact=True).fill(name)
                    page.get_by_label("Preset", exact=True).select_option("trial")
                    value = page.get_by_label("coal richness value", exact=True)
                    expect(value).to_have_value("6.6666667")
                    self.assertTrue(value.evaluate("el => el.checkValidity()"))
                    with page.expect_request(lambda req: req.url.endswith("/world") and
                                             req.post_data_json["operation"] == "create") as sent:
                        button(page, "Create map").click()
                    body = sent.value.post_data_json
                    self.assertEqual(body["preset"], "trial")
                    self.assertEqual(body["draft"]["settings"]["autoplace_controls"], {})
                    page.get_by_role("button", name=f"Map-{name}.zip", exact=False).wait_for()

    def test_content_browser(self):
        self.stage_host(content=configured)
        self.host.extend(["--activate", "127.0.0.1:34197"])
        self.launch_host()
        with sync_playwright() as p:
            for engine, width in [(p.chromium, 1360), (p.webkit, 390)]:
                with self.subTest(engine=engine.name):
                    browser = engine.launch()
                    try:
                        page = browser.new_page(viewport={"width": width, "height": 900})
                        page.set_default_timeout(10000)
                        self.check_editor(page, width)
                    finally:
                        browser.close()

    def check_editor(self, page, width):
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        if width == 390:
            page.add_init_script("""Object.defineProperty(navigator, 'clipboard', {value: undefined});
                document.execCommand = cmd => {
                    window.copied = document.querySelector('.clipboard-buffer').value;
                    return cmd === 'copy';
                }""")
        else:
            page.add_init_script("""Object.defineProperty(navigator, 'clipboard', {
                value: {writeText: async text => window.copied = text}})""")
        page.goto(self.base + "/play")
        button(page, "Open viewer").click()
        expect(page.locator(".join-panel")).to_contain_text("127.0.0.1:34197")
        button(page, "Copy IP").click()
        self.assertEqual(page.evaluate("window.copied"), "127.0.0.1:34197")
        button(page, "Copy invitation").click()
        invite = page.evaluate("window.copied")
        self.assertIn("127.0.0.1:34197", invite)
        self.assertIn("Factorio 2.1.28", invite)
        self.assertNotIn(SECRET, invite)
        page.evaluate("document.execCommand = () => false")
        if width == 390:
            button(page, "Copy IP").click()
            expect(page.locator(".copy-manually textarea")).to_have_value("127.0.0.1:34197")
        button(page, "Sign out").click()
        sign_in(page)
        page.get_by_role("link", name="Mods", exact=True).click()
        page.get_by_text("Mod Portal · Explore & updates", exact=True).click()
        page.route("**/portal", lambda route: route.fulfill(json={"results": [
            dict(name="library", version="3.0.0", title="Shared library", summary="Updated library")
        ]}))
        button(page, "Check updates").click()
        button(page, "Stage release").click()
        expect(page.get_by_label("Portal token")).to_be_visible()
        button(page, "Dismiss").click()
        page.get_by_text("Mod Portal · Explore & updates", exact=True).click()
        def toggle(name):
            return page.get_by_label("Enable " + name, exact=True)
        expect(toggle("base")).to_be_disabled()
        toggle("frontier").click()
        expect(page.locator(".pack-alert")).to_contain_text("Enable library 2.0.0")
        button(page, "Apply to draft").click()
        expect(toggle("library")).to_be_checked()
        page.locator(".mod-pick", has_text="Shared library").click()
        versions = page.get_by_label("Mod version")
        versions.select_option("1.0.0")
        button(page, "Apply to draft").click()
        expect(page.locator(".pack-alert")).to_contain_text("requires")
        versions.select_option("2.0.0")
        button(page, "Apply to draft").click()
        self.assertTrue(page.evaluate("document.documentElement.scrollWidth <= innerWidth"))
        toggle("orbits").click()
        expect(page.locator(".pack-alert")).to_contain_text("conflicts")
        start = button(page, "Create server with these mods")
        expect(start).to_be_disabled()
        toggle("orbits").click()
        toggle("library").click()
        expect(page.locator(".pack-alert")).to_contain_text("Disable frontier")
        button(page, "Keep selection").click()
        page.get_by_label("Filter mods").select_option("active")
        expect(page.locator(".mod-entry")).to_have_count(3)
        search = page.get_by_label("Search installed mods")
        search.fill("Pilot")
        expect(page.locator(".mod-entry")).to_have_count(1)
        start.click()
        page.get_by_label("Server name", exact=True).fill("Custom Rail")
        expect(button(page, "solo")).to_be_disabled()
        button(page, "versus").click()
        button(page, "Continue").click()
        page.get_by_text("Startup settings", exact=True).click()
        page.get_by_label("lab-toggle").uncheck()
        expect(button(page, "Next")).to_be_disabled()
        button(page, "Apply startup settings").click()
        button(page, "Next").click()
        page.get_by_text("Scenario save verified").wait_for()
        expect(page.get_by_role("img", name="Generated terrain preview")).to_be_hidden()
        button(page, "Back").click()
        button(page, "Back").click()
        button(page, "Freeplay").click()
        button(page, "Continue").click()
        expect(page.locator(".pack-list")).to_contain_text("frontier")
        expect(page.get_by_label("Mod pack")).to_have_value("custom")
        button(page, "Manage mods & DLC").click()
        expect(toggle("frontier")).to_be_checked()
        button(page, "Disable all").click()
        expect(toggle("library")).not_to_be_checked()
        self.assertTrue(page.evaluate("document.documentElement.scrollWidth <= innerWidth"))
        with page.expect_request(lambda req: req.url.endswith("/world")
                                 and req.post_data_json.get("operation") == "discover"
                                 and req.post_data_json.get("pack") == {"base": "2.1.28"}):
            button(page, "Confirm selection").click()
        expect(page.locator(".pack-list")).to_have_text("base")
        page.get_by_text("Mod packs", exact=True).click()
        page.get_by_label("Pack name").fill("Core")
        button(page, "Save pack").click()
        button(page, "Export pack").click()
        manifest = page.get_by_label("Pack manifest").input_value()
        self.assertEqual(json.loads(manifest)["pack"], {"base": "2.1.28"})
        page.get_by_label("Pack manifest").fill(json.dumps(dict(json.loads(manifest),
                                                         pack={"base": "2.1.28", "orbits": "2.1.28"})))
        button(page, "Import pack").click()
        expect(page.locator(".pack-list")).to_contain_text("orbits")
        button(page, "Load").click()
        expect(page.locator(".pack-list")).to_have_text("base")
        button(page, "Next").click()
        page.get_by_role("img", name="Generated terrain preview").wait_for()
        page.get_by_text("Map exchange string", exact=True).click()
        button(page, "Export preview string").click()
        button(page, "Copy exchange string").wait_for()
        page.get_by_label("Map exchange string").fill(">>>Zml4dHVyZQ==<<<")
        button(page, "Import string").click()
        expect(button(page, "Next")).to_be_enabled(timeout=12000)
        self.assertEqual(errors, [])
