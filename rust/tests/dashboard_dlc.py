"""DLC drafts with a base-only primary and an optional trusted second install."""
import json
import os
import shutil
import time

from playwright.sync_api import expect, sync_playwright

from compatibility import fingerprint
from dashboard_recovery import button, sign_in
from fixtures import SECRET, write_json


VERSION = "2.1.28"


class Expansion:
    def stage_expansion(self, content=None):
        self.stage_host(content=content)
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

    def stage_vanilla(self):
        from worlds import pack
        self.stage_expansion()
        pack(self.state / "install/data/lab-vanilla", False)

    def test_dlc_install_validation(self):
        install = self.stage_expansion()
        self.invoke(*self.host[:-1], self.state / "install", expected=1)
        write_json(install / "data/base/info.json", dict(name="base", version="2.1.27"))
        admin = self.launch_host()
        self.assertTrue(self.post(admin, "snapshot")["worlds"]["expansion_unavailable"])
        self.world(admin, "discover", 400, new_server=True,
                   pack={"base": VERSION, "elevated-rails": VERSION})

    def test_dlc_inventory_refreshes_dependencies(self):
        install = self.stage_expansion()
        admin = self.launch_host()
        session = self.post(admin, "snapshot")["session_id"]

        def rails():
            return self.post(admin, "pack", operation="enable", name="elevated-rails",
                             version=VERSION, pack={"base": VERSION}, session_id=session)

        original = rails()["pack"]
        self.assertEqual(original, {"base": VERSION, "elevated-rails": VERSION})
        path = install / "data/elevated-rails/info.json"
        info = json.loads(path.read_bytes())
        info["dependencies"] = ["base", "recycler"]
        write_json(path, info)
        updated = rails()
        self.assertFalse(updated["issues"])
        self.assertEqual(updated["pack"], dict(original, recycler=VERSION))
        self.world(admin, "discover", new_server=True, pack=updated["pack"])

        # Equal-length edits with restored mtime must also invalidate the catalog.
        stat = path.stat()
        path.write_bytes(path.read_bytes().replace(b"recycler", b"absentee"))
        os.utime(path, ns=(stat.st_atime_ns, stat.st_mtime_ns))
        self.assertTrue(rails()["issues"])
        self.world(admin, "discover", 400, new_server=True, pack=original)

    def test_dlc_folder_removed(self):
        install = self.stage_expansion()
        admin = self.launch_host()
        pins = {"base": VERSION, "elevated-rails": VERSION}
        child = self.world(admin, "create", **self.child_request(admin, pack=pins))["instance"]

        def inventory():
            return self.post(admin, "pack", operation="current", inventory=True,
                             session_id=self.post(admin, "snapshot")["session_id"])

        self.assertFalse(inventory()["expansion_unavailable"])
        (install / "data/quality").rename(self.root / "missing-quality")
        fallback = inventory()
        self.assertTrue(fallback["expansion_unavailable"])
        self.assertEqual([r["name"] for r in fallback["items"] if r["bundled"]], ["base"])
        self.world(admin, "discover", 409, new_server=True, pack=pins)
        install.rename(self.root / "offline")
        self.stop()
        admin = self.launch_host()  # Same command, including the missing path.
        self.assertTrue(inventory()["expansion_unavailable"])
        self.world(admin, "discover", new_server=True, pack={"base": VERSION})
        self.host_control(admin, "start", "running")
        self.host_control(admin, "stop", "stopped")
        other = self.client()
        self.post(other, "login", server=child, username="second", password=SECRET)
        self.assertEqual(self.post(other, "snapshot", server=child)["server"]["mods"], pins)
        with sync_playwright() as p, p.chromium.launch() as browser:
            page = browser.new_page()
            open_content(page, self.base)
            expect(page.locator(".dlc-note")).to_contain_text("Expansion installation unavailable")

    def test_dlc_bulk_scope(self):
        self.stage_expansion(content=community)
        admin = self.launch_host()
        session = self.post(admin, "snapshot")["session_id"]

        def bulk(action, pack, visible, expected=200):
            return self.post(admin, "pack", expected, operation="bulk", action=action,
                             session_id=session, visible=visible, pack=pack)

        base = {"base": VERSION}
        bulk("disable", base, ["base"], 400)
        bulk("enable", base, ["missing"], 400)
        sample = bulk("enable", base, ["sample"])["pack"]
        self.assertEqual(sample, dict(base, sample="1.0.0"))
        enabled = bulk("enable", sample, ["tools"])
        self.assertTrue(enabled["review"])
        self.assertEqual(set(enabled["pack"]), {"base", "sample", "tools", "quality", "recycler"})
        disabled = bulk("disable", enabled["pack"], ["recycler"])
        self.assertTrue(disabled["review"])
        self.assertEqual(disabled["pack"], sample)
        self.assertEqual(bulk("reset", enabled["pack"], ["sample"])["pack"],
                         dict(base, tools="1.0.0", quality=VERSION, recycler=VERSION))
        req = self.child_request(admin, pack=sample)
        child = self.world(admin, "create", **req)["instance"]
        mods = self.state / "servers" / child / "game/mods/mod-list.json"
        self.assertEqual({r["name"] for r in json.loads(mods.read_bytes())["mods"] if r["enabled"]},
                         set(sample))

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

    def test_background_discovery_is_scoped(self):
        self.stage_vanilla()
        admin = self.launch_host()
        other = self.admin()
        initial = self.post(admin, "snapshot")
        job = self.world(admin, "discover", 202, background=True, new_server=True,
                         pack={"base": VERSION, "elevated-rails": VERSION})["job"]
        self.world(other, "discovery_result", 409, job=job)
        for _ in range(100):
            result = self.world(admin, "discovery_result", job=job)
            if "progress" not in result:
                break
            self.assertIn("stage", result["progress"])
            time.sleep(.1)
        self.assertIn("catalog", result)
        self.assertEqual(result, self.world(admin, "discovery_result", job=job))
        after = self.post(admin, "snapshot")["status"]
        self.assertIsNone(after["pending"])
        self.assertNotEqual(initial["status"]["revision"], after["revision"])
        self.world(admin, "discover", new_server=True, vanilla=True)
        self.world(admin, "discovery_result", 409, job=job)

    def test_discovery_queue(self):
        self.stage_vanilla()
        self.launch_host()
        with sync_playwright() as p, p.chromium.launch() as browser:
            page = browser.new_page()
            launches = []
            polls = []

            def delay(route):
                data = route.request.post_data_json
                if data["operation"] == "discover":
                    launches.append(data)
                if data["operation"] == "discovery_result":
                    polls.append(data)
                    if len(polls) == 1:
                        return route.abort()
                    if len(polls) == 2:
                        return route.fulfill(json={"progress": {"stage": "Checking mods"}})
                route.continue_()

            page.route("**/world", delay)
            open_content(page, self.base)
            progress = page.get_by_role("progressbar", name="Preparing map settings")
            expect(progress).to_be_visible()
            expect(page.locator(".discovery time")).to_have_text("00:01")
            expect(button(page, "Retry discovery")).to_have_count(0)
            expect(button(page, "Next")).to_be_disabled()
            pack = page.get_by_label("Mod pack", exact=True)
            for value in ["vanilla", "current", "vanilla"]:
                pack.select_option(value)
            expect(page.locator(".discovery")).to_contain_text("latest selection")
            expect(button(page, "Next")).to_be_enabled(timeout=15000)
            expect(progress).to_be_hidden()
            self.assertEqual([x["vanilla"] for x in launches], [False, True])
            self.assertEqual(polls[0]["job"], polls[2]["job"])
            expect(page.locator(".pack-list div")).to_have_text(["base"])
            button(page, "Next").click()
            expect(page.locator("img.map-image")).to_be_visible()

    def test_discovery_conflict_and_retry(self):
        self.stage_expansion()
        self.launch_host()
        with sync_playwright() as p, p.chromium.launch() as browser:
            page = browser.new_page()
            starts = []
            failed = []

            def conflict(route):
                data = route.request.post_data_json
                if data["operation"] == "discover":
                    starts.append(data)
                    if len(starts) == 1:
                        return route.fulfill(status=409, json={})
                if data["operation"] == "discovery_result" and not failed:
                    response = route.fetch()
                    if "catalog" in response.json():
                        failed.append(data)
                        return route.fulfill(status=400, json={})
                    return route.fulfill(response=response)
                route.continue_()

            page.route("**/world", conflict)
            open_content(page, self.base)
            retry = button(page, "Retry discovery")
            expect(retry).to_be_visible(timeout=12000)
            expect(button(page, "Next")).to_be_disabled()
            self.assertEqual(len(starts), 2)
            retry.click()
            expect(button(page, "Next")).to_be_enabled(timeout=12000)
            expect(retry).not_to_be_visible()
            expect(page.get_by_label("Server name")).to_have_value("Rail yard")

    def test_dlc_wizard(self):
        self.stage_expansion()
        self.launch_host()
        with sync_playwright() as p:
            for engine, width in [(p.chromium, 1360), (p.webkit, 390)]:
                with self.subTest(engine=engine.name):
                    browser = engine.launch()
                    try:
                        page = browser.new_page(viewport={"width": width, "height": 900})
                        open_content(page, self.base)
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

    def test_dlc_filtered_changes_and_overrides(self):
        self.stage_expansion(content=community)
        self.launch_host()
        with sync_playwright() as p:
            for engine in (p.chromium, p.webkit):
                with self.subTest(engine=engine.name), engine.launch() as browser:
                    page = browser.new_page()
                    open_content(page, self.base)
                    check_filtered_changes(page)
                    check_overrides(page)


def community(game, mods):
    for name, deps in [("sample", []), ("tools", ["quality"])]:
        write_json(mods / name / "info.json", dict(name=name, version="1.0.0", dependencies=deps))
    write_json(mods / "settings.json", {"bool-setting": {
        "lab-toggle": dict(type="bool-setting", name="lab-toggle", setting_type="startup", default_value=True)
    }})


def open_content(page, base):
    page.set_default_timeout(10000)
    page.goto(base + "/play")
    sign_in(page)
    page.get_by_label("Server", exact=True).select_option("create-server")
    page.get_by_label("Server name", exact=True).fill("Rail yard")
    button(page, "Continue").click()


def check_filtered_changes(page):
    button(page, "Choose DLC").click()
    page.get_by_label("Filter mods").select_option("community")
    search = page.get_by_label("Search installed mods")
    search.fill("sample")
    button(page, "Enable all").click()
    expect(page.get_by_label("Enable sample")).to_be_checked()
    search.clear()
    button(page, "Enable all").click()
    expect(page.locator(".pack-alert")).to_contain_text("Enable quality")
    expect(page.locator(".pack-alert")).not_to_contain_text("space-age")
    button(page, "Keep selection").click()
    page.get_by_label("Filter mods").select_option("all")
    search.fill("Elevated Rails")
    button(page, "Enable all").click()
    expect(page.locator(".pack-alert")).to_contain_text("Enable elevated-rails")
    button(page, "Apply to draft").click()
    button(page, "Disable all").click()
    expect(page.get_by_label("Enable elevated-rails")).not_to_be_checked()
    button(page, "Confirm selection").click()
    expect(page.locator(".pack-list div")).to_have_text(["base", "sample"])


def check_overrides(page):
    def discover():
        return page.expect_response(lambda r: r.url.endswith("/world")
                                    and r.request.post_data_json.get("operation") == "discover")

    page.get_by_text("Startup settings", exact=True).click()
    page.get_by_label("lab-toggle").uncheck()
    with discover():
        button(page, "Apply startup settings").click()
    button(page, "Choose DLC").click()
    page.get_by_label("Enable elevated-rails").click()
    with discover() as response:
        button(page, "Confirm selection").click()
    assert response.value.status == 202
    expect(button(page, "Next")).to_be_enabled()
    page.get_by_text("Startup settings", exact=True).click()
    expect(page.get_by_label("lab-toggle")).not_to_be_checked()
    page.get_by_text("Mod packs", exact=True).click()
    button(page, "Export pack").click()
    field = page.get_by_label("Pack manifest")
    manifest = json.loads(field.input_value())
    assert manifest["startup"] == {"lab-toggle": False}
    manifest["startup"]["obsolete"] = True
    field.fill(json.dumps(manifest))
    page.once("dialog", lambda dialog: dialog.accept())
    button(page, "Import pack").click()
    expect(page.locator(".pack-alert")).to_contain_text("obsolete")
    expect(button(page, "Next")).to_be_disabled()
    with discover() as response:
        button(page, "Remove incompatible overrides").click()
    assert response.value.request.post_data_json["startup"] == {"lab-toggle": False}
    with page.expect_request(lambda req: req.url.endswith("/world")
                             and req.post_data_json.get("operation") == "preview") as request:
        button(page, "Next").click()
    assert request.value.post_data_json["startup"] == {"lab-toggle": False}
