"""DLC drafts with a base-only primary and an optional trusted second install."""
import json
import shutil

from playwright.sync_api import expect, sync_playwright

from compatibility import fingerprint
from dashboard_recovery import button, sign_in
from fixtures import SECRET, write_json


VERSION = "2.1.28"


class Expansion:
    def stage_expansion(self):
        self.stage_host()
        install = self.root / "expansion"
        shutil.copytree(self.state / "install", install)
        (install / "private.txt").write_text("local profile")
        for name, deps in [("elevated-rails", []), ("recycler", []),
                           ("quality", ["recycler >= 2.1.0"]),
                           ("space-age", ["quality", "elevated-rails"])]:
            write_json(install / "data" / name / "info.json",
                       dict(name=name, title=name.replace("-", " ").title(), version=VERSION,
                            expansion_required=True, dependencies=["base", *deps]))
        self.host.extend(["--expansion", install])
        return install

    def test_dlc_install_validation(self):
        install = self.stage_expansion()
        self.invoke(*self.host[:-1], self.state / "install", expected=1)
        write_json(install / "data/base/info.json", dict(name="base", version="2.1.27"))
        self.invoke(*self.host, expected=1)

    def test_dlc_publication(self):
        install = self.stage_expansion()
        parent = self.state / "game/mods"
        before = fingerprint(parent)
        admin = self.launch_host()
        session = self.post(admin, "snapshot")["session_id"]

        def enable(pack, name):
            result = self.post(admin, "pack", operation="enable", session_id=session,
                               name=name, version=VERSION, pack=pack)
            self.assertFalse(result["issues"])
            return result["pack"]

        current = self.post(admin, "pack", operation="current", session_id=session)["pack"]
        self.assertEqual(current, {"base": VERSION})
        rails = enable(current, "elevated-rails")
        self.assertEqual(set(rails), {"base", "elevated-rails"})
        self.assertEqual(set(enable(current, "quality")), {"base", "quality", "recycler"})
        both = enable(rails, "quality")
        self.assertEqual(set(both), {"base", "elevated-rails", "quality", "recycler"})
        self.world(admin, "discover", 403, pack=both)
        self.world(admin, "discover", 400, new_server=True, pack=dict(rails, quality=VERSION))
        req = self.child_request(admin, pack=both)
        (install / "data/quality/settings.lua").touch()
        self.world(admin, "create", 409, **req)
        req = self.child_request(admin, pack=both)
        child = self.state / "servers" / self.world(admin, "create", **req)["instance"]
        entries = json.loads((child / "game/mods/mod-list.json").read_bytes())["mods"]
        self.assertEqual({m["name"] for m in entries if m["enabled"]}, set(both))
        self.assertIn("space-age", [m["name"] for m in entries if not m["enabled"]])
        self.assertTrue((child / "install/data/quality/settings.lua").exists())
        self.assertFalse((child / "install/private.txt").exists())
        self.assertEqual(before, fingerprint(parent))
        self.assertFalse((self.state / "install/data/quality").exists())
        (install / "bin/changed").touch()
        self.world(admin, "discover", 409, new_server=True, pack=both)
        # An explicit base-only pack keeps the scripted engine fixtures in mods.
        req = self.child_request(admin, name="Base only", pack=current)
        base = self.state / "servers" / self.world(admin, "create", **req)["instance"]
        self.assertFalse((base / "install/data/quality").exists())
        self.stop()
        self.host = self.host[:-2]
        self.launch_host()
        owner = self.client()
        self.post(owner, "login", server=child.name, username="second", password=SECRET)
        snapshot = self.post(owner, "snapshot", server=child.name)
        self.assertEqual(snapshot["server"]["mods"], both)
        self.assertEqual(snapshot["status"]["state"], "stopped")

    def test_dlc_wizard(self):
        self.stage_expansion()
        self.launch_host()
        with sync_playwright() as p:
            for engine, width in [(p.chromium, 1360), (p.webkit, 390)]:
                with self.subTest(engine=engine.name):
                    browser = engine.launch()
                    try:
                        page = browser.new_page(viewport={"width": width, "height": 900})
                        page.set_default_timeout(10000)
                        page.goto(self.base + "/play")
                        sign_in(page)
                        page.get_by_label("Server", exact=True).select_option("create-server")
                        page.get_by_label("Server name", exact=True).fill("Rail yard")
                        button(page, "Continue").click()
                        button(page, "Choose DLC").click()
                        expect(page.get_by_label("Filter mods")).to_have_value("bundled")
                        search = page.get_by_label("Search installed mods")
                        search.fill("Elevated Rails")
                        rails = page.get_by_label("Enable elevated-rails")
                        rails.click()
                        expect(rails).to_be_checked()
                        search.clear()
                        page.get_by_label("Enable quality").click()
                        expect(page.locator(".pack-alert")).to_contain_text("Enable recycler")
                        button(page, "Apply to draft").click()
                        expect(page.get_by_label("Enable recycler")).to_be_checked()
                        expect(page.get_by_label("Enable space-age")).not_to_be_checked()
                        button(page, "Confirm selection").click()
                        expect(page.locator(".pack-list div")).to_have_text(
                            ["base", "elevated-rails", "quality", "recycler"])
                    finally:
                        browser.close()
