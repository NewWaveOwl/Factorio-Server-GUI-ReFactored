"""Archive deletion on disposable staged hosts only."""
import os
import shutil

from playwright.sync_api import expect, sync_playwright

from dashboard_recovery import button, sign_in


class Archives:
    def archive_fixture(self):
        self.stage_host()
        saves, backups = self.state / "game/saves", self.state / "backups"
        for folder in [saves, backups]:
            for name in ["Map-Alpha.zip", "Map-Beta.zip", "_autosave1.zip"]:
                shutil.copyfile(saves / "World.zip", folder / name)
        return saves, backups

    def test_archive_delete_guards(self):
        saves, backups = self.archive_fixture()
        os.link(saves / "World.zip", saves / "Alias.zip")
        admin = self.launch_host()
        guest = self.client()
        self.post(guest, "view")
        snapshot = self.post(admin, "snapshot")
        rows = snapshot["server"]
        ids = {f["name"]: f.get("delete_id") for f in rows["saves"]}
        self.assertIsNone(ids["World.zip"])
        one = ids["Map-Alpha.zip"]
        two = ids["Map-Beta.zip"]
        b = rows["backups"][0]["delete_id"]
        self.assertNotIn("delete_id", self.post(guest, "snapshot")["server"]["backups"][0])
        self.world(guest, "delete-backups", 403, confirmed=True, ids=[b])
        self.world(admin, "delete-saves", 400, ids=[one])
        for bad in [[], [one, one], [None]]:
            self.world(admin, "delete-saves", 400, confirmed=True, ids=bad)
        for bad in [b, ids["Alias.zip"], "World.zip", "../World.zip", "other"]:
            self.world(admin, "delete-saves", 409, confirmed=True, ids=[one, bad])
        # Same path, timestamp and bytes but a replacement file.
        other = saves / "Map-Beta.zip"
        other.rename(saves / "previous")
        shutil.copy2(saves / "previous", other)
        self.world(admin, "delete-saves", 409, confirmed=True, ids=[one, two])
        self.assertTrue(other.exists())
        self.assertTrue((saves / "Map-Alpha.zip").exists())
        self.assertEqual(len(list(backups.iterdir())), 3)
        self.world(admin, "switch", name="Map-Alpha.zip")
        self.world(admin, "delete-saves", 409, confirmed=True, ids=[one])
        self.assertTrue((saves / "Map-Alpha.zip").exists())

    def test_archive_delete_limit(self):
        saves, backups = self.archive_fixture()
        for i in range(148):
            shutil.copyfile(saves / "World.zip", backups / f"{i}-{'x' * 44}.zip")
        admin = self.launch_host()
        ids = [e["delete_id"] for e in self.post(admin, "snapshot")["server"]["backups"]]
        self.assertEqual(len(ids), 151)
        self.world(admin, "delete-backups", 400, confirmed=True, ids=ids)
        self.assertEqual(len(list(backups.iterdir())), 151)
        result = self.world(admin, "delete-backups", confirmed=True, ids=ids[:150])
        self.assertEqual(result["deleted"], 150)
        self.assertEqual(len(list(backups.iterdir())), 1)

    def test_archive_delete_running_and_stopped(self):
        saves, backups = self.archive_fixture()
        admin = self.launch_host()
        self.host_control(admin, "start", "running")
        data = self.post(admin, "snapshot")["server"]
        save_ids = [e["delete_id"] for e in data["saves"] if e["name"].startswith("Map-")]
        backup_ids = [e["delete_id"] for e in data["backups"] if e["name"].startswith("Map-")]
        self.world(admin, "delete-saves", 409, confirmed=True, ids=save_ids)
        result = self.world(admin, "delete-backups", confirmed=True, ids=backup_ids)
        self.assertEqual(result["deleted"], 2)
        self.assertEqual([f.name for f in backups.iterdir()], ["_autosave1.zip"])
        self.assertEqual(len(list(saves.glob("Map-*.zip"))), 2)
        self.host_control(admin, "stop", "stopped")
        self.world(admin, "delete-saves", confirmed=True, ids=save_ids)
        self.assertFalse(list(saves.glob("Map-*.zip")))
        self.assertTrue((saves / "World.zip").is_file())
        self.stop()
        self.assertEqual(self.post(self.launch_host(), "snapshot")["server"]["selected"], "World.zip")

    def test_archive_delete_browser(self):
        saves, backups = self.archive_fixture()
        self.launch_host()
        with sync_playwright() as p, p.chromium.launch(channel=os.getenv("TEST_CHROME_CHANNEL")) as browser:
            page = browser.new_page(viewport={"width": 1360, "height": 900})
            page.set_default_timeout(15000)
            page.goto(self.base + "/play#server/" + self.a)
            button(page, "Open viewer").click()
            page.locator("nav a").nth(6).click()
            expect(page.locator(".catalog li button")).to_have_count(4)
            expect(page.locator(".archive-delete, .marked-row")).to_have_count(0)
            button(page, "Sign out").click()
            sign_in(page)
            page.locator("nav a").nth(6).click()
            box = lambda name: page.get_by_role("checkbox", name="Select " + name, exact=True)
            expect(box("World.zip")).to_be_disabled()
            box("Map-Alpha.zip").check()
            button(page, "Backups · 3").click()
            expect(button(page, "Delete selected (0)")).to_be_disabled()
            button(page, "Delete backup").click()
            dialog = page.get_by_role("dialog")
            expect(dialog.locator("li")).to_have_count(1)
            button(page, "Cancel").click()
            self.assertEqual(len(list(backups.iterdir())), 3)
            page.get_by_label("Search archives").fill("map-")
            button(page, "Select all visible").click()
            button(page, "Delete selected (2)").click()
            expect(dialog.locator("li")).to_have_count(2)
            expect(dialog).not_to_contain_text("_autosave")
            button(page, "Delete permanently").click()
            button(page, "Backups · 1").wait_for()
            self.assertEqual([f.name for f in backups.iterdir()], ["_autosave1.zip"])
            page.get_by_label("Search archives").fill("")
            page.set_viewport_size({"width": 390, "height": 840})
            button(page, "Saves · 4").click()
            box("Map-Alpha.zip").check()
            box("_autosave1.zip").check()
            button(page, "Delete selected (2)").click()
            expect(dialog).not_to_contain_text("World.zip")
            self.assertTrue(page.evaluate("document.documentElement.scrollWidth <= innerWidth"))
            button(page, "Delete permanently").click()
            button(page, "Saves · 2").wait_for()
            self.assertEqual(sorted(f.name for f in saves.glob("*.zip")), ["Map-Beta.zip", "World.zip"])
