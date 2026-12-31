"""Browser regressions for interrupted reads and changed access policies."""
import time

from playwright.sync_api import expect

from fixtures import SECRET


def button(page, name):
    return page.get_by_role("button", name=name, exact=True)


def sign_in(page, username="owner"):
    page.locator('input[name="username"]').fill(username)
    page.locator('input[name="password"]').first.fill(SECRET)
    button(page, "Sign in").click()


def server_navigation(case, browser):
    page = browser.new_page()
    page.set_default_timeout(12000)
    prefix = case.base + "/play#server/"
    page.goto(prefix + case.a)
    sign_in(page)
    users = button(page, "Users & access")
    users.wait_for()
    picker = page.get_by_label("Server", exact=True)
    page.get_by_role("link", name="Research", exact=True).click()
    expect(page).to_have_url(prefix + case.a + "/research")
    users.click()
    button(page, "Save access policy").wait_for()
    # Block the new directory to prove removal does not wait for a network read.
    held = []
    page.route("**/api/v1/servers", lambda route: held.append(route), times=1)
    with page.expect_response(f"**/{case.a}/logout") as logout, page.expect_request("**/api/v1/servers"):
        page.goto(prefix + case.b)
    case.assertTrue(logout.value.ok)
    expect(users).to_have_count(0)
    expect(button(page, "Save access policy")).to_have_count(0)
    expect(button(page, "Sign out")).to_have_count(0)
    held.pop().continue_()
    button(page, "Sign in").wait_for()
    expect(picker).to_have_value(case.b)
    page.goto(prefix + "missing")
    page.get_by_role("heading", name="Server unavailable").wait_for()
    expect(picker).to_have_value("")
    expect(button(page, "Sign in")).to_have_count(0)
    picker.select_option(case.a)
    expect(page).to_have_url(prefix + case.a)
    button(page, "Sign in").wait_for()
    page.go_back()
    page.get_by_role("heading", name="Server unavailable").wait_for()
    page.close()


def delayed_diagnostics(case, browser):
    page = browser.new_page()
    page.set_default_timeout(10000)
    pending = []
    page.route("**/diagnostics", lambda route: pending.append(route), times=1)
    page.goto(case.base)
    sign_in(page)
    with page.expect_request("**/diagnostics"):
        button(page, "Settings").click()
        button(page, "Maintenance").click()
    users = button(page, "Users & access")
    disabled = users.is_disabled()
    users.evaluate("el => el.click()")
    pending.pop().continue_()
    case.assertTrue(disabled)
    page.get_by_text("Recent actions", exact=True).wait_for()
    users.click()
    button(page, "Save access policy").wait_for()
    page.locator("li").filter(has_text="owner").first.wait_for()
    case.assertEqual(page.get_by_text("Recent actions", exact=True).count(), 0)
    page.close()


def shared_session(case, browser):
    # Pages in the same context share the server's session cookie.
    context = browser.new_context()
    context.set_default_timeout(12000)
    first, second = context.new_page(), context.new_page()
    first.goto(case.base)
    sign_in(first)
    button(first, "Users & access").click()
    button(first, "Save access policy").wait_for()
    accounts = first.locator("li").filter(has_text="owner")
    accounts.wait_for()
    first.locator('input[name="username"]').fill("admin-draft")

    second.goto(case.base)
    button(second, "Open viewer").click()
    button(first, "Request admin access").wait_for()
    case.assertEqual(accounts.count(), 0)
    case.assertEqual(first.locator('input[name="username"], select[name="mode"]').count(), 0)
    case.assertEqual(button(first, "Users & access").count(), 0)
    first.get_by_role("link", name="Overview", exact=True).wait_for()

    # The replacement session must also receive subsequent access changes.
    second.goto(case.base)
    sign_in(second)
    button(first, "Users & access").wait_for()
    case.assertEqual(accounts.count(), 0)

    # A different administrator must not inherit the first account's panel either.
    button(first, "Users & access").click()
    accounts.wait_for()
    second.goto(case.base)
    sign_in(second, "alternate")
    first.get_by_role("link", name="Overview", exact=True).wait_for()
    case.assertEqual(accounts.count(), 0)
    button(first, "Users & access").wait_for()
    context.close()


def reconnect_switch(case, context):
    first, second = context.new_page(), context.new_page()
    first.add_init_script("""
        window.WebSocket = class extends WebSocket {
            constructor(url) {
                super(url);
                window.currentSocket = this;
                this.addEventListener("message", () => window.lastSocket = this);
            }
        };
    """)
    first.goto(case.base)
    sign_in(first)
    button(first, "Users & access").click()
    button(first, "Save access policy").wait_for()
    first.wait_for_function("!!window.lastSocket")
    second.goto(case.base)

    # Pause the completed admin read. The following handshake will carry the
    # new viewer cookie even though the previous snapshot still says admin.
    pending = []
    first.route("**/snapshot", lambda route: pending.append((route, route.fetch())), times=1)
    first.evaluate("window.currentSocket.close()")
    for _ in range(100):
        if pending:
            break
        first.wait_for_timeout(50)
    case.assertEqual(len(pending), 1, "Expected a reconnect snapshot")
    route, response = pending.pop()
    case.assertEqual(response.json()["role"], "admin")
    button(second, "Open viewer").click()
    button(second, "Request admin access").wait_for()
    # A mismatched frame must clear privileged controls before the new read succeeds.
    first.route("**/snapshot", lambda route: route.fulfill(status=503), times=1)
    route.fulfill(response=response)
    first.get_by_role("status").filter(has_text="Stale").wait_for()
    case.assertEqual(first.locator('select[name="mode"]').count(), 0)
    case.assertEqual(first.locator("li").filter(has_text="owner").count(), 0)
    button(first, "Request admin access").wait_for()


def guest_request(case, context, name):
    first, second = context.new_page(), context.new_page()
    first.goto(case.base)
    button(first, "Open viewer").click()
    button(first, "Request admin access").click()
    first.locator('[name="username"]').fill(name)
    for field in ["new_password", "confirm"]:
        first.locator(f'[name="{field}"]').fill(SECRET)
    button(first, "Send request").click()
    first.locator("code").wait_for()
    second.goto(case.base)
    return first, second


def replace_guest(case, context):
    first, second = guest_request(case, context, "guest-" + context.browser.browser_type.name)
    button(second, "Open viewer").click()
    button(second, "Request admin access").wait_for()
    first.locator("code").wait_for(state="detached")
    first.get_by_role("link", name="Overview", exact=True).wait_for()
    case.assertEqual(button(first, "Send request").count(), 0)


def denied_status(case, context):
    first, second = guest_request(case, context, "denied-" + context.browser.browser_type.name)
    # Keep snapshot recovery unavailable while the new cookie is in use.
    first.route("**/snapshot", lambda route: route.fulfill(status=503))
    button(second, "Open viewer").click()
    button(second, "Request admin access").wait_for()
    with first.expect_response("**/track") as lookup:
        button(first, "Check status").click()
    case.assertEqual(lookup.value.status, 403)
    first.locator("code").wait_for(state="detached")


def fallback(case, browser):
    page = browser.new_page()
    page.set_default_timeout(12000)
    # Real browser handshake failure on the same disposable loopback service.
    page.add_init_script("""
        window.WebSocket = class extends WebSocket {
            constructor(url) { super(url.replace(/\\/events$/, "/unavailable")); }
        };
    """)
    reads = []

    def fresh_snapshot(route):
        response = route.fetch()
        if response.ok:
            data = response.json()
            reads.append(time.monotonic())
            # Vary more than the status so skipping equal snapshots cannot mask a remount.
            data["server"]["name"] = f"Refresh {len(reads)}"
            route.fulfill(response=response, json=data)
        else:
            route.fulfill(response=response)

    page.route("**/snapshot", fresh_snapshot)
    page.goto(case.base)
    sign_in(page)
    button(page, "Users & access").click()
    editor = page.locator('input[name="username"]')
    editor.fill("draft-account")
    editor.focus()
    previous = len(reads)
    page.locator(".tools strong").filter(has_text=f"Refresh {previous + 2} ").wait_for()
    case.assertEqual(editor.input_value(), "draft-account")
    case.assertTrue(editor.evaluate("el => document.activeElement === el"))
    case.post(case.admin(), "policy", current_password=SECRET, mode="private")
    button(page, "Sign in").wait_for()
    case.assertEqual(button(page, "Apply account change").count(), 0)
    page.close()


def retry(case, browser):
    page = browser.new_page()
    page.set_default_timeout(12000)
    page.goto(case.base)
    button(page, "Open viewer").click()
    refresh = button(page, "Refresh")
    refresh.wait_for()
    attempts = []

    def once_unavailable(route):
        attempts.append(time.monotonic())
        if len(attempts) == 1:
            route.fulfill(status=503)
        else:
            route.continue_()

    page.route("**/snapshot", once_unavailable)
    refresh.click()
    stale = page.get_by_role("status").filter(has_text="Stale")
    stale.wait_for()
    # The collapsed server details also contain the name. Check the visible list.
    page.locator(".activity").get_by_text("A.zip", exact=True).wait_for()
    case.assertEqual(refresh.get_attribute("aria-disabled"), "true")
    # A regular Playwright click would wait for the retry to finish.
    refresh.dispatch_event("click")
    stale.wait_for(state="hidden")
    case.assertEqual(len(attempts), 2)
    case.assertGreaterEqual(attempts[1] - attempts[0], 4.9)
    # A queued retry must not read the former instance after switching.
    attempts.clear()
    refresh.click()
    stale.wait_for()
    page.get_by_label("Server", exact=True).select_option(case.b)
    button(page, "Open viewer").wait_for()
    page.wait_for_timeout(5300)
    case.assertEqual(len(attempts), 1)
    page.close()


def policy(case, browser, server, generate_otp):
    pages = [browser.new_page() for _ in range(3)]
    enroll, existing, viewer = pages
    for page in pages:
        page.set_default_timeout(12000)
        page.goto(case.base)
        button(page, "Sign in").wait_for()
        if server != case.a:
            page.get_by_label("Server", exact=True).select_option(server)
        case.assertEqual(page.locator('[name="otp"]').count(), 0)
    case.post(case.admin(server), "policy", server=server, current_password=SECRET,
              two_factor=True, new_password="guest-new", confirm="guest-new")
    button(viewer, "Open viewer").click()
    viewer.get_by_label("Viewer password", exact=True).fill("guest-new")
    button(viewer, "Open viewer").click()
    button(viewer, "Request admin access").wait_for()
    sign_in(enroll)
    key = enroll.locator("code").inner_text()
    field = enroll.get_by_label("Authenticator code")
    field.wait_for()
    if time.time() % 30 > 26:
        time.sleep(4)
    field.fill(generate_otp(key))
    sign_in(enroll)
    button(enroll, "Users & access").wait_for()
    # An already enrolled account receives otp_required without an enrollment key.
    sign_in(existing)
    existing.get_by_label("Authenticator code").wait_for()
    case.assertEqual(existing.locator("code").count(), 0)
    for page in pages:
        page.close()
