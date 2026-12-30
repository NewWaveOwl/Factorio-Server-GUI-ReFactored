"""Exercise managed worlds through a private dashboard with a scripted engine."""
import base64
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
        button("+ New map").click()
        planet = page.get_by_role("combobox", name="Planet", exact=True)
        planet.wait_for()
        label("Map name").fill(f"Rail {width}")
        planet.select_option("ice")
        label("snow size").fill("1.5")
        self.assertEqual(label("snow richness").count(), 0)
        button("Preview map").click()
        page.get_by_text("This planet supports preview only.").wait_for()
        self.assertTrue(button("Create map").is_disabled())
        planet.select_option("nauvis")
        label("coal richness").fill("1.7")
        button("Preview map").click()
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
        page.get_by_text("Active world", exact=True).wait_for()
        fit()
        if width == 1360:
            label("Server").select_option("create-server")
            label("Server name").fill("Northern Rail")
            planet.wait_for()
            label("Owner username").fill("railowner")
            label("Game password").fill("rail-player-secret")
            label("New password").fill(SECRET)
            label("Confirm password").fill(SECRET)
            button("Preview map").click()
            button("Create server").click()
            page.get_by_text("Server created.", exact=False).wait_for()
            label("Username").fill("railowner")
            label("Password").fill(SECRET)
            button("Sign in").click()
            page.locator("footer").filter(has_text="Northern Rail").wait_for()
            button("Start").wait_for()
        self.assertFalse(errors, errors)

    def test_create_managed_server(self):
        self.stage_host()
        admin = self.launch_host()
        self.world(admin, "discover", new_server=True)
        req = dict(**self.draft("Another"), new_server=True)
        preview = self.world(admin, "preview", **req)
        info = self.post(admin, "snapshot")["worlds"]
        req.update(preview=preview["preview"], username="second", password=SECRET,
                   confirm=SECRET, game_password="private-game", players=8, memory=0, port=info["next_port"])
        self.world(admin, "create", 400, **dict(req, port=int(info["address"].rsplit(":", 1)[1])))
        self.assertFalse((self.state / "servers").exists())
        new = self.world(admin, "create", **req)["instance"]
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
