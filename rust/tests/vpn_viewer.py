"""Read-only VPN admission, administrator handoff and live revocation."""
from http.client import HTTPConnection, HTTPSConnection
import json
import socket

from playwright.sync_api import expect, sync_playwright

from fixtures import SECRET


class ViewerTests:
    @property
    def viewer(self):
        return "--viewer-http", f"{self.address}:{self.viewer_port}"

    @property
    def origin(self):
        return f"http://{self.viewer[1]}"

    def rules(self, client, **options):
        interfaces = self.post(client, "admin")["interfaces"]
        adapter = next(i["name"] for i in interfaces if i["address"] == self.address and i["up"])
        return dict(current_password=SECRET, mode="vpn-viewer", adapter=adapter,
                    range=f"{self.address}/32", confirm_sharing=True) | options

    def read(self, action, expected=200, source=None, instance=None, data=None, **extra):
        client = HTTPConnection(self.address, self.viewer_port, timeout=10,
                                source_address=(source or self.address, 0))
        try:
            headers = {"Content-Type": "application/json", "X-Refactored": "1",
                       "Origin": self.origin, **extra}
            if action == "servers":
                client.request("GET", "/api/v1/servers", headers=headers)
            else:
                client.request("POST", f"/api/v1/{instance or self.a}/{action}",
                               json.dumps(data or {}), headers)
            response = client.getresponse()
            self.assertEqual(response.status, expected, action)
            self.assertIsNone(response.getheader("Set-Cookie"))
            if expected == 200:
                return json.loads(response.read())
        finally:
            client.close()

    def test_viewer_policy(self):
        self.imported(*self.listener(), *self.viewer)
        local = self.admin()
        rules = self.rules(local)
        self.read("servers", 403)
        self.post(local, "policy", 400, **dict(rules, mode="trusted-vpn", confirm_http_admin=True))
        self.post(local, "policy", 400, **dict(rules, confirm_sharing=False))
        self.post(local, "policy", 400, new_password=SECRET, confirm=SECRET, **rules)
        self.post(local, "policy", **dict(rules, mode="everyone"))
        self.read("servers", 403)
        self.post(self.admin(), "policy", **rules)
        self.assertEqual([s["id"] for s in self.read("servers")["servers"]], [self.a])
        self.read("snapshot", 403, instance=self.b)
        self.read("snapshot", 403, Origin="http://other.invalid")
        self.read("snapshot", 403, Host="other.invalid")
        self.read("snapshot", 403, data={"password": "discard"})
        # A real HTTPS session must confer no privileges on the viewer port.
        client = HTTPSConnection(self.address, self.https_port, context=self.context, timeout=10)
        try:
            client.request("POST", f"/api/v1/{self.a}/login",
                           json.dumps(dict(username="owner", password=SECRET)),
                           {"Content-Type": "application/json", "X-Refactored": "1",
                            "Origin": f"https://{self.address}:{self.https_port}"})
            response = client.getresponse()
            self.assertEqual(response.status, 200)
            cookie = response.getheader("Set-Cookie")
            self.assertIn("Secure", cookie)
            cookie = cookie.split(";")[0]
        finally:
            client.close()
        snapshot = self.read("snapshot", Cookie=cookie)
        self.assertEqual((snapshot["role"], snapshot["user"]), ("viewer", ""))
        self.assertNotIn("interfaces", snapshot)
        self.assertNotIn("worlds", snapshot)
        for action in ("login", "setup", "logout", "view", "admin", "policy", "diagnostics",
                       "world", "control", "member", "locale", "password", "request", "verify"):
            self.read(action, 403, Cookie=cookie)
        self.post(self.admin(), "policy", **dict(rules, mode="admins"))
        self.read("snapshot", 403)

    def test_viewer_peer_range(self):
        self.imported(*self.viewer)
        local = self.admin()
        self.post(local, "policy", **self.rules(local, range="192.0.2.2/32"))
        self.read("snapshot", source="192.0.2.2")
        self.read("snapshot", 403, source="192.0.2.3", **{"X-Forwarded-For": "192.0.2.2"})

    def test_viewer_only(self):
        self.stage_host()
        with socket.socket() as occupied:
            occupied.bind((self.address, self.viewer_port))
            occupied.listen()
            self.invoke(*self.host, "--autostart", *self.viewer, expected=1)
            self.assertFalse((self.state / "game/.runtime-owner").exists())
        self.host.extend(self.viewer)
        local = self.launch_host()
        self.post(local, "policy", **self.rules(local))
        self.assertIsNone(self.read("servers")["servers"][0]["admin_link"])
        self.assertEqual(self.read("snapshot")["role"], "viewer")
        self.read("login", 403)

    def test_share_links(self):
        self.imported(*self.listener(), *self.viewer)
        with sync_playwright() as p:
            browser = p.chromium.launch()
            try:
                page = browser.new_page()
                page.set_default_timeout(12000)
                # Exercise both copy controls without changing the user's clipboard.
                page.add_init_script("""Object.defineProperty(navigator, 'clipboard', {
                    value: {writeText: async value => {window.copied = value}}
                })""")
                page.goto(self.base + "/play")
                page.get_by_label("Server", exact=True).select_option(self.b)

                def open_access():
                    page.get_by_label("Username", exact=True).fill("owner")
                    page.get_by_label("Password", exact=True).fill(SECRET)
                    page.get_by_role("button", name="Sign in", exact=True).click()
                    page.get_by_role("button", name="Users & access").click()

                open_access()
                form = page.locator("form").filter(has_text="Save access policy")
                form.get_by_role("combobox", name="Sharing", exact=True).select_option("vpn-viewer")
                form.get_by_label("Allowed peer range").fill(f"{self.address}/32")
                form.get_by_label("I verified this interface and peer range").check()
                form.get_by_label("Your password").fill(SECRET)
                # Saving revokes all sessions and refreshes the directory before re-login.
                with page.expect_response("**/api/v1/servers"):
                    form.get_by_role("button", name="Save access policy").click()
                open_access()
                for label, origin in [("viewer", self.origin), ("admin", f"https://{self.address}:{self.https_port}")]:
                    page.get_by_role("button", name=f"Copy {label} link").click()
                    page.wait_for_function("url => window.copied === url", arg=f"{origin}/play#server/{self.b}")
                self.assertEqual([s["id"] for s in self.read("servers")["servers"]], [self.b])
            finally:
                browser.close()

    def test_revoked_server_link(self):
        self.imported(*self.listener(), *self.viewer)
        local = self.admin()
        rules = self.rules(local)
        self.post(local, "policy", **rules)
        self.post(self.admin(self.b), "policy", server=self.b, **rules)
        prefix = self.origin + "/play#server/"
        with sync_playwright() as p:
            browser = p.chromium.launch()
            try:
                page = browser.new_page()
                page.set_default_timeout(12000)
                reads = []
                page.on("request", lambda req: reads.append(req.url) if req.url.endswith("/snapshot") else None)
                page.goto(prefix + self.a)
                picker = page.get_by_label("Server", exact=True)
                admin = page.get_by_role("link", name="Admin sign in (HTTPS)")
                admin.wait_for()
                page.goto(prefix + self.b)
                expect(picker).to_have_value(self.b)
                expect(admin).to_have_attribute("href", f"https://{self.address}:{self.https_port}/play#server/{self.b}")
                reads.clear()
                self.post(self.admin(self.b), "policy", server=self.b, mode="private", current_password=SECRET)
                for reload in (False, True):
                    if reload:
                        page.reload()
                    page.get_by_role("heading", name="Server unavailable").wait_for()
                    expect(picker).to_have_value("")
                    expect(page).to_have_url(prefix + self.b)
                    expect(admin).to_have_count(0)
                    expect(page.get_by_role("heading", name="Server overview")).to_have_count(0)
                    self.assertFalse(any(url.endswith(f"/{self.a}/snapshot") for url in reads))
                picker.select_option(self.a)
                expect(page).to_have_url(prefix + self.a)
                page.get_by_role("heading", name="Server overview").wait_for()
                expect(picker).to_have_value(self.a)
            finally:
                browser.close()

    def test_viewer_browser(self):
        self.stage_host()
        self.host.extend(("--activate", "127.0.0.1:34197", *self.listener(), *self.viewer))
        local = self.launch_host()
        self.post(local, "member", current_password=SECRET, operation="create",
                  username="railadmin", role="admin", new_password="temporary", confirm="temporary")
        self.post(local, "policy", **self.rules(local))
        links = self.post(self.admin(), "admin")
        self.assertEqual(links["viewer_link"], f"{self.origin}/play#server/{self.a}")
        with sync_playwright() as p:
            browser = p.chromium.launch()
            try:
                page = browser.new_page()
                page.set_default_timeout(12000)
                frames = []
                page.on("websocket", lambda ws: ws.on("framereceived", lambda frame: frames.append(frame)))
                page.goto(links["viewer_link"])
                page.get_by_role("heading", name="Server overview").wait_for()
                for code, heading in [("ru", "Обзор сервера"), ("zh", "服务器概览"), ("en", "Server overview")]:
                    page.locator("select.language").select_option(code)
                    page.get_by_role("heading", name=heading).wait_for()
                    expect(page.locator(".commands")).to_have_count(0)
                page.get_by_role("heading", name="Server overview").wait_for()
                expect(page.locator(".join-panel")).to_contain_text("127.0.0.1:34197")
                # Intercept the HTTP fallback's real copy event before it reaches the OS.
                page.evaluate("""document.addEventListener("copy", event => {
                    event.preventDefault();
                    window.invitation = document.querySelector(".clipboard-buffer").value;
                })""")
                page.get_by_role("button", name="Copy invitation").click()
                invite = page.evaluate("window.invitation")
                self.assertIn(links["viewer_link"], invite)
                self.assertNotIn(links["admin_link"], invite)
                self.assertIn("127.0.0.1:34197", invite)
                expect(page.locator("input[type=password], form, .commands")).to_have_count(0)
                self.assertEqual(page.context.cookies(), [])
                admin = page.get_by_role("link", name="Admin sign in (HTTPS)")
                expect(admin).to_have_attribute("href", links["admin_link"])
                # Only this browser fixture accepts the disposable test issuer.
                secure = browser.new_page(ignore_https_errors=True)
                secure.set_default_timeout(12000)
                secure.goto(links["viewer_link"])
                secure.get_by_role("link", name="Admin sign in (HTTPS)").click()
                expect(secure).to_have_url(links["admin_link"])
                secure.get_by_label("Username", exact=True).fill("railadmin")
                secure.get_by_label("Password", exact=True).fill("temporary")
                secure.get_by_role("button", name="Sign in", exact=True).click()
                secure.get_by_label("New password", exact=True).fill("permanent")
                secure.get_by_label("Confirm password", exact=True).fill("permanent")
                secure.get_by_label("Username", exact=True).fill("railadmin")
                secure.get_by_label("Password", exact=True).fill("temporary")
                secure.get_by_role("button", name="Sign in", exact=True).click()
                secure.get_by_role("button", name="Start", exact=True).wait_for()
                self.assertTrue(frames)
                self.assertEqual(json.loads(frames[0])["session_id"], "vpn-viewer")
                self.post(self.admin(), "policy", mode="private", current_password=SECRET)
                page.get_by_text("Viewer access is disabled", exact=False).wait_for()
                expect(page.get_by_role("heading", name="Server overview")).to_have_count(0)
                expect(page.locator("input[type=password]")).to_have_count(0)
            finally:
                browser.close()
