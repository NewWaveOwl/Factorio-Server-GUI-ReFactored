"""Exercise the actual hash links, browser history and per-server page state."""
from playwright.sync_api import expect

PAGES = {
    "Overview": "Server overview",
    "Player map": "Player map",
    "Production": "Production statistics",
    "Resources": "Resources",
    "Research": "Research",
    "Mods": "Mod manager",
    "Saves & Backups": "Saves & Backups",
}


def expect_page(page, label):
    expect(page.locator('nav [aria-current="page"]')).to_have_text(label)
    expect(page.get_by_role("heading", level=1)).to_have_text(PAGES[label])
    page.evaluate("document.fonts.ready")
    page.evaluate("Promise.all(Array.from(document.images, img => img.decode()))")
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth"), label


def check_navigation(browser, url, width):
    page = browser.new_page(viewport={"width": width, "height": 900})
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    # A reload can legitimately revalidate a cached stylesheet or module with 304.
    page.on("response", lambda response: errors.append((response.status, response.url))
            if response.status >= 400 else None)
    page.goto(url + "#map/Unknown")
    nav = page.get_by_role("navigation", name="Dashboard")
    server = page.get_by_role("combobox", name="Server")
    expect_page(page, "Player map")
    expect(page.locator("main")).to_contain_text("Selected player unavailable")
    expect(page.locator(".marker[aria-current]")).to_have_count(0)
    page.goto(url + "#mods")
    expect_page(page, "Mods")
    expect(page.locator("main")).to_contain_text("Krastorio 2")
    expect(nav.get_by_role("link")).to_have_count(len(PAGES))
    assert page.locator(".server-picker").evaluate("""picker =>
        picker.lastElementChild.getBoundingClientRect().right <=
        picker.querySelector('select').getBoundingClientRect().right""")
    for label in PAGES:
        nav.get_by_role("link", name=label, exact=True).click()
        expect_page(page, label)
    page.go_back()
    expect_page(page, "Mods")
    page.go_forward()
    expect_page(page, "Saves & Backups")
    page.reload()
    expect_page(page, "Saves & Backups")

    nav.get_by_text("Overview").press("Enter")
    expect_page(page, "Overview")
    page.locator(".player a").filter(has_text="Atlas").click()
    expect_page(page, "Player map")
    expect(page.get_by_role("region", name="Atlas", exact=True)).to_contain_text("-94, -75")
    page.get_by_role("link", name="Locate Vega").click()
    expect(page.get_by_role("region", name="Vega", exact=True)).to_contain_text("121, 67")
    server.select_option("valley")
    expect(page).to_have_url(url + "#map")
    expect(page.locator("main")).to_contain_text("Map unavailable")
    expect(page.locator(".marker")).to_have_count(0)
    expect(page.locator("main")).not_to_contain_text("Vega")
    for label, text in [
        ("Production", "Production data unavailable"),
        ("Research", "Research data unavailable"),
        ("Mods", "No mods installed"),
        ("Saves & Backups", "No backups available"),
    ]:
        nav.get_by_text(label, exact=True).click()
        expect_page(page, label)
        expect(page.locator("main")).to_contain_text(text)
        expect(server).to_have_value("valley")
    server.select_option("orbit")
    expect_page(page, "Saves & Backups")
    expect(page.locator("main")).to_contain_text("Rail expansion")
    assert not errors, errors
    page.close()
