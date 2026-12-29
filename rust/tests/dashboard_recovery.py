"""Browser regressions for interrupted reads and changed access policies."""
import time

from fixtures import SECRET


def button(page, name):
    return page.get_by_role("button", name=name, exact=True)


def sign_in(page, username="owner"):
    page.locator('input[name="username"]').fill(username)
    page.locator('input[name="password"]').first.fill(SECRET)
    button(page, "Sign in").click()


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
    page.get_by_text("A.zip", exact=True).wait_for()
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
