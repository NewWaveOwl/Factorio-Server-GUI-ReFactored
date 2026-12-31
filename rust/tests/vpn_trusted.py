"""The HTTP admin surface must require both listener and per-server consent."""
from playwright.sync_api import expect, sync_playwright

from dashboard import SECRET, otp


class TrustedTests:
    @property
    def trusted(self):
        return "--trusted-vpn-http", self.viewer[1]

    def trusted_call(self, action, **kwargs):
        kwargs.setdefault("source", self.address)
        return self.remote(action, trusted=True, **kwargs)

    def allow_trusted(self, local, **options):
        rules = self.rules(local, mode="trusted-vpn", confirm_http_admin=True, **options)
        self.post(local, "policy", **rules)

    def test_trusted_isolation(self):
        self.imported(*self.listener(), *self.trusted)
        local = self.admin()
        rules = self.rules(local)
        self.post(local, "policy", 400, **dict(rules, mode="trusted-vpn"))
        self.post(local, "policy", **rules)
        self.trusted_call("servers", expected=403)
        self.assertIsNone(self.read("servers")["servers"][0]["trusted_link"])
        self.allow_trusted(self.admin())
        self.post(self.admin(self.b), "policy", server=self.b, **dict(rules, mode="everyone"))
        listing = self.trusted_call("servers")["servers"]
        self.assertEqual([s["id"] for s in listing], [self.a])
        login = dict(username="owner", password=SECRET)
        self.trusted_call("login", data=login, instance=self.b, expected=403)
        self.trusted_call("login", data=login, origin="http://wrong.invalid", expected=403)
        self.trusted_call("view", expected=403)
        self.read("login", 403)
        plain = self.trusted_call("login", data=login)
        self.assertIn(f"Path=/admin/api/v1/{self.a}/", plain)
        self.assertIn("HttpOnly; SameSite=Strict", plain)
        self.assertNotIn("Secure", plain)
        secure = self.remote("login", source=self.address, data=login)
        self.assertIn("Secure", secure)
        plain, secure = plain.split(";")[0], secure.split(";")[0]
        self.assertEqual(self.read("snapshot", Cookie=plain)["role"], "viewer")
        self.trusted_call("snapshot", cookie=secure.replace("refactored=", "refactored_vpn="), expected=403)
        self.remote("snapshot", source=self.address, cookie=plain.replace("refactored_vpn=", "refactored="), expected=403)
        self.assertEqual(self.trusted_call("snapshot", cookie=plain)["role"], "admin")
        self.assertEqual(self.remote("snapshot", source=self.address, cookie=secure)["role"], "admin")
        self.trusted_call("policy", data=rules, cookie=plain, expected=403)
        self.trusted_call("logout", cookie=plain)
        self.trusted_call("snapshot", cookie=plain, expected=403)

    def test_trusted_range(self):
        self.imported(*self.trusted)
        self.allow_trusted(self.admin(), range="192.0.2.2/32")
        login = dict(username="owner", password=SECRET)
        self.trusted_call("login", source="192.0.2.3", data=login, expected=403)
        cookie = self.trusted_call("login", source="192.0.2.2", data=login).split(";")[0]
        self.trusted_call("snapshot", source="192.0.2.3", cookie=cookie, expected=403)

    def test_trusted_otp(self):
        self.imported(*self.trusted)
        local = self.admin()
        self.post(local, "member", operation="create", username="spectator", role="viewer",
                  new_password="temporary", confirm="temporary", current_password=SECRET)
        self.allow_trusted(local, two_factor=True)
        self.trusted_call("login", data=dict(username="spectator", password="temporary"), expected=403)
        login = dict(username="owner", password=SECRET)
        challenge = self.trusted_call("login", data=login)
        cookie = self.trusted_call("login", data=dict(login, challenge=challenge["challenge"],
                                                      otp=otp(challenge["enroll"])))
        self.assertEqual(self.trusted_call("snapshot", cookie=cookie.split(";")[0])["role"], "admin")

    def test_private_server_confirmation(self):
        self.stage_host()
        self.host.extend(self.trusted)
        self.allow_trusted(self.launch_host())
        local = self.client()

        def local_ids():
            servers = local.get(self.base + "/api/v1/servers", timeout=5).json()["servers"]
            return {row["id"] for row in servers}

        before = local_ids()
        with sync_playwright() as p:
            browser = p.chromium.launch()
            try:
                page = browser.new_page()
                page.set_default_timeout(15000)
                label = lambda text: page.get_by_label(text, exact=True)
                button = lambda text: page.get_by_role("button", name=text, exact=True)
                page.goto(f"{self.origin}/admin#server/{self.a}")
                label("Username").fill("owner")
                label("Password").fill(SECRET)
                button("Sign in").click()
                label("Server").select_option("create-server")
                label("Server name").fill("Private Rail")
                button("Continue").click()
                button("Manage mods & DLC").click()
                expect(page.get_by_text("Mod Portal · Explore & updates", exact=True)).to_have_count(0)
                expect(page.locator(".mod-rows")).to_contain_text("No DLC installed")
                button("Confirm selection").click()
                expect(label("Server name")).to_have_value("Private Rail")
                button("Next").click()
                button("Next").click()
                label("Owner username").fill("railowner")
                label("Game password").fill("rail-player-secret")
                label("New password").fill(SECRET)
                label("Confirm password").fill(SECRET)
                button("Review").click()
                with page.expect_response("**/admin/api/v1/servers"):
                    button("Create server").click()
                page.get_by_role("heading", name="Server created", exact=True).wait_for()
                expect(page.locator("main")).to_contain_text("VPN access requires approval on the server PC")
                expect(page.get_by_text("Users & access", exact=False)).to_be_visible()
                expect(page.get_by_text("Server unavailable", exact=True)).to_have_count(0)
                expect(page.locator(".commands, input[type=password]")).to_have_count(0)
                expect(label("Server")).to_have_value("")
                remote = self.trusted_call("servers")["servers"]
                self.assertEqual([row["id"] for row in remote], [self.a])
                created = local_ids() - before
                self.assertEqual(len(created), 1)
                child = created.pop()
                expect(page).to_have_url(f"{self.origin}/admin#server/{child}")
                # The confirmation belongs only to the completed creation.
                label("Server").select_option(self.a)
                button("Sign in").wait_for()
                page.go_back()
                page.get_by_role("heading", name="Server unavailable").wait_for()
                expect(page.get_by_role("heading", name="Server created")).to_have_count(0)
                # Only the new owner's local approval admits this VPN peer.
                owner = self.client()
                self.post(owner, "login", server=child, username="railowner", password=SECRET)
                rules = self.rules(self.admin(), mode="trusted-vpn", confirm_http_admin=True)
                self.post(owner, "policy", server=child, **rules)
                page.reload()
                button("Sign in").wait_for()
                expect(label("Server")).to_have_value(child)
            finally:
                browser.close()

    def test_trusted_browser(self):
        self.stage_host()
        self.host.extend(self.trusted)
        local = self.launch_host()
        self.post(local, "member", current_password=SECRET, operation="create",
                  username="railadmin", role="admin", new_password="temporary", confirm="temporary")
        with sync_playwright() as p:
            browser = p.chromium.launch()
            try:
                owner = browser.new_page()
                owner.set_default_timeout(12000)
                owner.goto(self.base + "/play")
                owner.get_by_label("Username", exact=True).fill("owner")
                owner.get_by_label("Password", exact=True).fill(SECRET)
                owner.get_by_role("button", name="Sign in", exact=True).click()
                owner.get_by_role("button", name="Users & access").click()
                form = owner.locator("form").filter(has_text="Save access policy")
                form.get_by_role("combobox", name="Sharing", exact=True).select_option("trusted-vpn")
                form.get_by_label("Allowed peer range").fill(f"{self.address}/32")
                form.get_by_label("I verified this interface and peer range").check()
                form.get_by_label("I accept that HTTP admin passwords").check()
                form.get_by_label("Your password").fill(SECRET)
                with owner.expect_response("**/api/v1/servers"):
                    form.get_by_role("button", name="Save access policy").click()
                links = self.post(self.admin(), "admin")
                self.assertIsNone(links["admin_link"])
                self.assertEqual(links["trusted_link"], f"{self.origin}/admin#server/{self.a}")
                page = browser.new_context().new_page()
                page.set_default_timeout(12000)
                page.goto(links["viewer_link"])
                page.get_by_role("link", name="Admin sign in (HTTP)", exact=True).click()
                expect(page).to_have_url(links["trusted_link"])
                page.get_by_text("Your password and session rely", exact=False).wait_for()
                for change in (False, True):
                    if change:
                        page.get_by_label("New password", exact=True).fill("permanent")
                        page.get_by_label("Confirm password", exact=True).fill("permanent")
                    page.get_by_label("Username", exact=True).fill("railadmin")
                    page.get_by_label("Password", exact=True).fill("temporary")
                    page.get_by_role("button", name="Sign in", exact=True).click()
                page.get_by_role("button", name="Start", exact=True).click()
                page.locator(".toolbar .status").filter(has_text="running").wait_for()
                page.get_by_role("button", name="Save & stop", exact=True).click()
                page.locator(".toolbar .status").filter(has_text="stopped").wait_for()
                viewer = page.context.new_page()
                viewer.goto(links["viewer_link"])
                viewer.get_by_role("heading", name="Server overview").wait_for()
                expect(viewer.locator(".commands, input[type=password]")).to_have_count(0)
                http_admin = viewer.get_by_role("link", name="Admin sign in (HTTP)", exact=True)
                http_admin.wait_for()
                with viewer.expect_response("**/api/v1/servers"), viewer.expect_response("**/snapshot"):
                    viewer.get_by_role("button", name="Refresh", exact=True).click()
                http_admin.wait_for()
                admin = self.admin()
                with viewer.expect_response("**/api/v1/servers"), viewer.expect_response("**/snapshot"):
                    self.post(admin, "policy", **self.rules(admin))
                expect(http_admin).to_have_count(0)
                expect(viewer.get_by_role("heading", name="Server overview")).to_be_visible()
                expect(page.locator(".commands")).to_have_count(0, timeout=10000)
                page.get_by_text("Trusted VPN admin access is disabled", exact=False).wait_for()
                expect(page.locator("input[type=password]")).to_have_count(0)
                self.trusted_call("servers", expected=403)
                self.assertEqual(self.read("snapshot")["role"], "viewer")
            finally:
                browser.close()
