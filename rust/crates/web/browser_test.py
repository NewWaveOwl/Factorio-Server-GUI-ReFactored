"""Run the built sample overview on an ephemeral loopback port."""
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread

from playwright.sync_api import expect, sync_playwright
from navigation_test import check_navigation

ROOT = Path(__file__).resolve().parent


class PreviewHandler(SimpleHTTPRequestHandler):
    extensions_map = {**SimpleHTTPRequestHandler.extensions_map, ".wasm": "application/wasm"}

    def log_message(self, *_):
        pass


def check_load_failure(browser, url, resource):
    page = browser.new_page()
    page.route(f"**/{resource}", lambda route: route.abort())
    page.goto(url)
    expect(page.get_by_role("alert")).to_contain_text("Unable to load the preview")
    page.evaluate("document.fonts.ready")
    page.close()


def check_components(page):
    activity = page.get_by_role("region", name="Recent activity")
    expect(activity).to_contain_text("Autosave every 5 min")
    cpu = page.get_by_role("region", name="CPU load")
    expect(cpu.locator(".track div")).to_have_css("background-color", "rgb(255, 195, 98)")
    atlas = page.locator(".player").filter(has_text="Atlas")
    expect(atlas.locator("b")).to_have_css("color", "rgb(84, 206, 245)")
    # Render copies in the first slot without disturbing Leptos-owned nodes.
    for component, selector, prop in (
        (cpu, ".track div", "backgroundColor"),
        (atlas, "b", "color"),
    ):
        assert component.evaluate("""(node, [selector, prop]) => {
            const copy = node.cloneNode(true);
            const color = el => getComputedStyle(el.querySelector(selector))[prop];
            const original = color(node);
            node.parentElement.prepend(copy);
            const first = color(copy);
            copy.remove();
            return original === first;
        }""", [selector, prop])


def check_overview(browser, url, width):
    page = browser.new_page(viewport={"width": width, "height": 850})
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.on("response", lambda response: errors.append(response.url) if not response.ok else None)
    page.clock.install(time=1_700_000_000)
    page.clock.pause_at(1_700_000_060)
    page.goto(url)
    status = page.get_by_role("status")
    server = page.get_by_role("combobox", name="Server")
    refresh = page.get_by_role("button", name="Refresh")
    expect(status).to_have_text("Loading…")
    page.evaluate("document.fonts.ready")
    position = refresh.bounding_box()
    page.clock.run_for(500)
    expect(status).to_have_text("Running")
    assert refresh.bounding_box() == position
    expect(page.locator(".player")).to_have_count(4)
    expect(page.locator("footer")).to_contain_text("30 mods")
    check_components(page)
    page.evaluate("document.fonts.ready")
    page.evaluate("Promise.all(Array.from(document.images, img => img.decode()))")
    assert page.evaluate("""Array.from(document.images).every(img =>
        !img.getClientRects().length ||
        (Math.abs(img.width - img.naturalWidth) <= 1 &&
         Math.abs(img.height - img.naturalHeight) <= 1))""")
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    page.keyboard.press("Tab")
    expect(server).to_be_focused()
    if browser.browser_type.name == "webkit":
        server.select_option("valley")
    else:
        page.keyboard.press("ArrowDown")
    expect(server).to_have_value("valley")
    page.clock.run_for(150)
    expect(page.get_by_text("No players online")).to_be_visible()
    expect(page.locator("footer")).to_contain_text("Vanilla")
    expect(page.get_by_role("region", name="Recent activity")).to_contain_text("Autosave every 10 min")
    # Start the slower modded fetch, then return to the vanilla fixture.
    server.select_option("orbit")
    expect(status).to_have_text("Loading…")
    server.select_option("valley")
    page.clock.run_for(150)
    expect(status).to_have_text("Running")
    page.clock.run_for(500)  # Exceed the superseded sample's 450 ms latency.
    expect(page.locator(".player")).to_have_count(0)
    expect(page.locator("footer")).to_contain_text("Vanilla")
    page.keyboard.press("Tab")
    expect(refresh).to_be_focused()
    page.keyboard.press("Enter")
    expect(status).to_have_text("Refreshing…")
    expect(refresh).to_be_focused()
    expect(refresh).to_be_disabled()
    assert refresh.bounding_box() == position
    page.clock.run_for(60)
    page.keyboard.press("Enter")
    page.clock.run_for(60)
    expect(status).to_have_text("Running")
    expect(refresh).to_be_enabled()
    expect(refresh).to_be_focused()
    assert refresh.bounding_box() == position
    # Refresh mounts new image elements. Finish their loads before closing the tab.
    page.evaluate("Promise.all(Array.from(document.images, img => img.decode()))")
    assert not errors, errors
    page.close()


if __name__ == "__main__":
    handler = partial(PreviewHandler, directory=ROOT / "dist")
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as http, sync_playwright() as pw:
        Thread(target=http.serve_forever, daemon=True).start()
        try:
            url = f"http://127.0.0.1:{http.server_port}/"
            for engine in (pw.chromium, pw.webkit):
                with engine.launch() as browser:
                    for resource in ("refactored_web.js", "refactored_web_bg.wasm"):
                        check_load_failure(browser, url, resource)
                    for width in (390, 414, 1160):
                        check_overview(browser, url, width)
                        print(f"{engine.name} viewer passed at {width}px")
                    for width in (390, 1160, 1360):
                        check_navigation(browser, url, width)
                        print(f"{engine.name} navigation passed at {width}px")
        finally:
            http.shutdown()
