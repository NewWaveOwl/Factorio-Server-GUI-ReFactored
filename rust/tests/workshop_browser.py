"""Exercise the embedded Leptos workshop against actual loopback API responses."""
import tempfile
from pathlib import Path
from playwright.sync_api import sync_playwright, expect
from workshop import fixture
from workshop_client import Client, ROOT, MANAGER


def run(browser, root):
    source = root / "source"
    fixture(source)
    c = Client(root / "lab", source, ROOT / "target/release" / MANAGER.name)
    try:
        page = browser.new_page()
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.goto(c.url + "/#" + c.token)
        button = lambda name: page.get_by_role("button", name=name, exact=True)
        expect(button("Apply & verify")).to_be_disabled()
        button("Library").click()
        page.locator("article").filter(has_text="example").get_by_text("Stage").click()
        expect(button("Apply & verify")).to_be_enabled()
        # A failed or mismatched response must not leave server 1 actionable.
        picker = page.locator("select")
        route = "**/api/servers/2"
        staged = c.view("1")
        page.route(route, lambda r: r.fulfill(status=503, body="Failed to load server 2"))
        picker.select_option(label="2")
        expect(page.get_by_role("status")).to_contain_text("Failed to load server 2")
        expect(picker).to_have_value("2")
        expect(button("Apply & verify")).to_have_count(0)
        expect(button("Stage")).to_have_count(0)
        page.unroute(route)
        page.route(route, lambda r: r.fulfill(json=staged))
        button("Refresh").click()
        expect(page.get_by_role("status")).to_contain_text("unexpected server view")
        expect(button("Apply & verify")).to_have_count(0)
        page.unroute(route)
        button("Refresh").click()
        expect(button("Apply & verify")).to_be_enabled()
        expect(picker).to_have_value("2")
        assert c.view("1") == staged
        picker.select_option(label="1")
        expect(button("Apply & verify")).to_be_enabled()
        expect(picker).to_have_value("1")
        button("Apply & verify").click()
        expect(page.get_by_text("Applied and verified")).to_be_visible(timeout=20000)
        button("Manifest").click()
        expect(button("Disable")).to_be_visible()
        button("Roll back").click()
        expect(page.get_by_text("Previous configuration restored")).to_be_visible(timeout=20000)
        expect(button("Disable")).to_have_count(0)
        page.locator("select").select_option(label="2")
        expect(button("Disable")).to_be_visible()
        for tab in ("Collections", "Saves", "Settings", "Versions", "Portal", "Library", "Manifest"):
            button(tab).click()
            page.set_viewport_size({"width": 390, "height": 844})
            assert page.evaluate("document.documentElement.scrollWidth <= window.innerWidth"), tab
        assert not errors, errors
    finally:
        c.stop()


if __name__ == "__main__":
    with sync_playwright() as p:
        for engine in (p.chromium, p.webkit):
            with tempfile.TemporaryDirectory() as temp:
                browser = engine.launch()
                try:
                    run(browser, Path(temp))
                    print(engine.name, "passed")
                finally:
                    browser.close()
