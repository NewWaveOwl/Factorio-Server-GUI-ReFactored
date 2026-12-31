"""Installed packages, new-server drafts and per-instance game invitations."""
import json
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


class Content:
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

    def test_content_browser(self):
        self.stage_host(content=installed)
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
        self.assertEqual(errors, [])
