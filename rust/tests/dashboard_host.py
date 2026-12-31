"""M8 host tests use the synthetic loopback engine and fresh dashboard state."""
import json
import os
import shutil
import subprocess
import time

from playwright.sync_api import sync_playwright

from compatibility import CLI, SUFFIX, TARGET, fingerprint
from fixtures import SECRET, generate, write_json


class HostedGame:
    def stage_host(self, selection="Load Latest", reports=False, content=None):
        from worlds import archive, pack
        source, lab = self.root / "source", self.root / "lab"
        generate(source)
        catalog = source / "servers/servers.json"
        document = json.loads(catalog.read_bytes())
        game = document["servers"][0]
        game.update(bind_ip="127.0.0.1", last_save=selection)
        paths = game["paths"]
        paths["factorio_binary"] += SUFFIX
        shutil.copy2(TARGET / ("lab-engine" + SUFFIX), source / paths["factorio_binary"])
        write_json(source / paths["version_dir"] / "data/server-settings.example.json", {})
        archive(source / paths["saves_dir"] / "Selected.zip")
        pack(source / paths["mods_dir"], False)
        if content:
            content(source / paths["version_dir"], source / paths["mods_dir"])
        if reports:
            from telemetry import publish
            publish(source / paths["mods_dir"], 600, 228)
        archive(source / paths["mods_dir"] / "world.bin", b"progress")
        os.utime(source / paths["saves_dir"] / "A.zip", (1_600_000_000,) * 2)
        write_json(catalog, document)
        self.invoke("import", "--source", source, "--destination", lab)
        before = fingerprint(lab)
        value = self.invoke("dashboard", "stage", lab, self.state, "1", "0", "--trust-game")
        self.a = value["instance"]
        self.assertFalse(value["activated"])
        self.assertEqual(before, fingerprint(lab))
        self.assertEqual((self.state / "game/saves/World.zip").read_bytes(),
                         (source / paths["saves_dir"] / "Selected.zip").read_bytes())
        self.host = ["dashboard", "host", self.state, "0", "0", "--trust-game"]
        if reports:
            self.host.append("--save-reports")

    def launch_host(self):
        self.proc = subprocess.Popen([CLI, *self.host], text=True, stdout=subprocess.PIPE,
                                     stderr=subprocess.PIPE)
        self.base = self.proc.stdout.readline().strip()
        self.assertTrue(self.base.startswith("http://127.0.0.1:"))
        return self.admin()

    def test_host_migrates_go_latest_label(self):
        # A newer save arrived after Go rendered its selection label.
        self.stage_host("Load Latest (A.zip)")
        snapshot = self.post(self.launch_host(), "snapshot")
        self.assertEqual(snapshot["server"]["import_selection"], "Load Latest")
        self.assertEqual(snapshot["server"]["selected"], "World.zip")

    def host_control(self, admin, operation, state, outcome="Completed"):
        snap = self.post(admin, "snapshot")
        request = dict(operation=operation, session_id=snap["session_id"], revision=snap["status"]["revision"])
        self.post(admin, "control", 202, **request)
        self.post(admin, "control", 409, **request)
        for _ in range(150):
            status = self.post(admin, "snapshot")["status"]
            if not status["pending"]:
                self.assertEqual(status["state"], state, status)
                self.assertTrue(status["result"].startswith(outcome), status)
                return
            time.sleep(0.1)
        self.fail(operation)

    def reject_control(self, admin, operation):
        snap = self.post(admin, "snapshot")
        self.post(admin, "control", 409, operation=operation, session_id=snap["session_id"],
                  revision=snap["status"]["revision"])

    def test_host_recovers_interrupted_startup(self):
        self.stage_host()
        game = self.state / "game"
        mode = game / "mode"
        marker = game / ".runtime-owner"
        mode.write_text("offline")
        admin = self.launch_host()
        self.reject_control(admin, "retry")
        self.host_control(admin, "start", "starting", "Failed")
        lease, start = marker.read_text().splitlines()
        pid, phase = start.split()
        self.assertEqual(phase, "starting")
        self.reject_control(admin, "start")
        self.host_control(admin, "retry", "starting", "Failed")
        self.assertEqual(marker.read_text().splitlines(), [lease, start])
        mode.unlink()
        self.host_control(admin, "retry", "running")
        self.assertEqual(marker.read_text().splitlines(), [lease, start, f"{pid} running"])
        self.reject_control(admin, "retry")
        self.host_control(admin, "backup", "running")
        self.host_control(admin, "stop", "stopped")
        self.assertFalse(marker.exists())

        # A confirmed stop must also be possible directly from the interrupted state.
        mode.write_text("offline")
        self.host_control(admin, "start", "starting", "Failed")
        mode.unlink()
        self.host_control(admin, "stop", "stopped")
        self.assertFalse(marker.exists())

    def test_host_fails_closed(self):
        self.stage_host()
        self.invoke(*self.host, "--activate", "0.0.0.0:34197", expected=1)
        self.invoke(*self.host, "--activate", "127.0.0.1:34198", expected=1)
        moved = self.root / "copied"
        shutil.copytree(self.state, moved)
        self.invoke("dashboard", "host", moved, "0", "0", "--trust-game", expected=1)
        (self.state / "game/mods/mod-list.json").write_text("{}")
        self.invoke(*self.host, expected=1)

    def test_host_scheduled_backup_after_last_player_leaves(self):
        self.stage_host()
        self.host[4] = "3"
        self.host.append("--autostart")
        game = self.state / "game"
        (game / "last-player-left").touch()
        admin = self.launch_host()
        for _ in range(100):
            status = self.post(admin, "snapshot")["status"]
            if not status["pending"] and "backup" in status["result"]:
                break
            time.sleep(0.1)
        self.assertFalse((game / "last-player-left").exists())
        self.assertTrue(status["result"].startswith("Completed"), status)
        self.assertTrue(status["last_backup"], status)
        backup = next((self.state / "backups").glob("*.zip"))
        self.assertEqual((game / "saves/World.zip").read_bytes(), backup.read_bytes())
        self.host_control(admin, "stop", "stopped")

    def test_host_reports_follow_the_save_without_a_live_exporter(self):
        self.stage_host(reports=True)
        game = self.state / "game"
        world = game / "saves/World.zip"
        # The lab copies the source mtime on Windows, even during disconnect.
        os.utime(world, (1_600_000_000,) * 2)
        original, mods = world.read_bytes(), fingerprint(game / "mods")
        admin = self.launch_host()
        guest = self.client()
        self.post(guest, "view")

        def report(previous=None, autosave=False):
            for _ in range(100):
                status = self.post(guest, "snapshot")["status"]
                data = status.get("saved_report")
                if data and not data.get("refreshing") and data["saved_at"] != previous and data["autosave"] == autosave:
                    self.assertNotIn("players", data)
                    self.assertNotIn("Pilot", json.dumps(data))
                    self.assertNotIn("telemetry", status)
                    return data
                time.sleep(0.1)
            self.fail(f"report refresh failed: {status.get('save_reader')} previous={previous} current={data and data['saved_at']}")

        (game / "saves/_autosave8.zip").write_bytes(b"unrelated old rotation")
        first = report()
        self.assertEqual(first["research"][0]["current"], "alien-science")
        self.assertEqual(first["areas"][0]["flows"][0]["made"], 228)
        self.assertEqual(len(first["areas"][0]["chart"]["cells"]), 289)
        self.assertEqual(original, world.read_bytes())
        self.host_control(admin, "start", "running")
        time.sleep(7)
        self.assertEqual(first, report())
        other = guest.get(self.base + "/api/v1/servers", timeout=5).json()["servers"][1]["id"]
        self.post(guest, "view", server=other)
        self.assertNotIn("saved_report", self.post(guest, "snapshot", server=other)["status"])
        (game / "autosave-request").touch()
        report(first["saved_at"], autosave=True)
        self.assertEqual(world.read_bytes(), original)
        (game / "last-player-left").touch()
        report(first["saved_at"])
        self.host_control(admin, "stop", "stopped")
        self.assertEqual(mods, fingerprint(game / "mods"))
        self.world(admin, "discover")
        draft = self.draft()
        preview = self.world(admin, "preview", **draft)
        created = self.world(admin, "create", preview=preview["preview"], **draft)["created"]
        self.world(admin, "switch", name=created)
        os.utime(game / "saves" / created, (1_600_000_100,) * 2)
        self.host_control(admin, "start", "running")
        self.assertEqual(report()["saved_at"], 1_600_000_100)
        self.host_control(admin, "stop", "stopped")
        self.world(admin, "switch", name="World.zip")
        world.write_bytes(b"invalid")
        self.assertNotIn("saved_report", self.post(guest, "snapshot")["status"])

    def test_host_control_and_backup(self):
        self.stage_host()
        admin = self.launch_host()
        guest = self.client()
        self.post(guest, "view")
        view = self.post(guest, "snapshot")
        self.post(guest, "control", 403, operation="start", session_id=view["session_id"],
                  revision=view["status"]["revision"])
        self.post(admin, "control", 403, operation="start", session_id=view["session_id"],
                  revision=view["status"]["revision"])
        other = guest.get(self.base + "/api/v1/servers", timeout=5).json()["servers"][1]["id"]
        account = self.admin(other)
        session = self.post(account, "snapshot", server=other)["session_id"]
        self.post(account, "control", 403, server=other, operation="start",
                  session_id=session, revision=view["status"]["revision"])

        self.host_control(admin, "start", "running")
        self.host_control(admin, "backup", "running")
        backup, = (self.state / "backups").glob("*.zip")
        world = self.state / "game/saves/World.zip"
        self.assertEqual(world.read_bytes(), backup.read_bytes())
        self.host_control(admin, "restart", "running")
        self.host_control(admin, "stop", "stopped")
        before = world.read_bytes()
        self.stop()
        admin = self.launch_host()
        self.assertEqual(world.read_bytes(), before)
        self.assertEqual(self.post(admin, "snapshot")["status"]["state"], "stopped")
        self.stop()
        self.host.extend(["--activate", "127.0.0.1:34197"])
        admin = self.launch_host()
        self.assertEqual(admin.get(self.base + "/api/v1/servers", timeout=5).json()["mode"], "production")
        self.assertEqual(self.post(admin, "snapshot")["status"]["state"], "stopped")

    def delayed_retry(self, page, admin):
        game = self.state / "game"
        marker = game / ".runtime-owner"
        exit_signal = game / "exit-fixture"
        mode = game / "mode"
        mode.write_text("offline")
        page.get_by_role("button", name="Start", exact=True).click()
        retry = page.get_by_role("button", name="Retry connection")
        retry.wait_for()
        self.assertTrue(marker.exists())
        mode.unlink()

        # Hold the actual browser request before admission. Let the host reap
        # the original child, then remove the signal so a new launch is visible.
        def after_exit(route):
            exit_signal.touch()
            for _ in range(50):
                state = self.post(admin, "snapshot")["status"]["state"]
                if state == "failed":
                    break
                time.sleep(0.05)
            self.assertEqual(state, "failed")
            self.assertFalse(marker.exists())
            exit_signal.unlink()
            route.continue_()

        page.route("**/control", after_exit, times=1)
        with page.expect_response("**/control") as reply:
            retry.click()
        self.assertEqual(reply.value.status, 409)
        request = reply.value.request.post_data_json
        self.assertEqual(request["operation"], "retry")
        status = self.post(admin, "snapshot")["status"]
        self.assertEqual(status["revision"], request["revision"])
        self.assertEqual(status["state"], "failed")
        self.assertIsNone(status["pending"])
        self.assertFalse(marker.exists())

    def check_toolbar(self, page, button, width):
        page.set_viewport_size({"width": 1360, "height": 900})
        page.evaluate("document.fonts.ready")
        self.assertEqual(page.locator(".metric").count(), 5)
        self.assertEqual(page.locator("nav a[aria-current]").inner_text(), "Overview")
        self.assertEqual(page.locator(".toolbar").bounding_box()["height"], 58)
        self.assertEqual(page.locator("nav").bounding_box()["y"], 73)
        self.assertEqual(page.locator("nav a").first.bounding_box()["height"], 44)
        self.assertEqual(page.locator(".commands button").count(), 5)
        self.assertTrue(page.evaluate("document.documentElement.scrollWidth <= innerWidth"))
        color = lambda control: control.evaluate("el => getComputedStyle(el).backgroundColor")
        save, stop = button("Save"), button("Save & stop")
        self.assertTrue(stop.is_disabled())
        self.assertEqual(color(stop), "rgb(58, 58, 58)")
        self.assertEqual(color(save), color(stop))
        self.assertTrue(button("Start").is_enabled())
        page.locator("nav a").nth(1).hover()
        self.assertEqual(color(page.locator("nav a").nth(1)), "rgb(228, 153, 34)")
        page.mouse.move(0, 0)
        page.set_viewport_size({"width": width, "height": 850})

    def test_host_browser(self):
        self.stage_host()
        admin = self.launch_host()
        with sync_playwright() as runtime:
            for engine, width in [(runtime.chromium, 390), (runtime.webkit, 1160)]:
                with self.subTest(engine=engine.name):
                    browser = engine.launch()
                    try:
                        page = browser.new_page(viewport={"width": width, "height": 850})
                        page.set_default_timeout(15000)
                        page.goto(self.base + "/play")
                        button = lambda label: page.get_by_role("button", name=label, exact=True)
                        button("Open viewer").click()
                        button("Request admin access").wait_for()
                        self.assertEqual(button("Start").count(), 0)
                        button("Sign out").click()
                        page.get_by_label("Server", exact=True).select_option(self.a)
                        page.locator('input[name="username"]').fill("owner")
                        page.locator('input[name="password"]').fill(SECRET)
                        button("Sign in").click()
                        page.get_by_text("REHEARSAL", exact=True).wait_for()
                        self.check_toolbar(page, button, width)
                        button("Settings").click()
                        button("Help").click()
                        page.get_by_text("Game recovery", exact=True).wait_for()
                        button("Dashboard").click()
                        mode = self.state / "game/mode"
                        mode.write_text("offline")
                        button("Start").click()
                        button("Retry connection").wait_for()
                        mode.unlink()
                        for label, op in [("Retry connection", "retry"), ("Back up", "backup"),
                                          ("Save & stop", "stop")]:
                            if op == "backup":
                                self.assertTrue(button("Start").is_disabled())
                                self.assertEqual(button("Save & stop").evaluate(
                                    "el => getComputedStyle(el).backgroundColor"), "rgb(255, 105, 97)")
                            with page.expect_response("**/control") as response:
                                button(label).click()
                            self.assertEqual(response.value.status, 202)
                            page.get_by_text("Completed · " + op, exact=True).wait_for()
                        self.assertTrue(page.evaluate("document.documentElement.scrollWidth <= innerWidth"))
                        self.delayed_retry(page, admin)
                    finally:
                        browser.close()
