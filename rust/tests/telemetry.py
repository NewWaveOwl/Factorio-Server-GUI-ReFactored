"""M6 fixtures exercise the real viewer path without installing a game."""
import json
import os
import sqlite3
import time
from contextlib import closing, contextmanager
from pathlib import Path


def publish(folder, tick, made, mods=None):
    frame = dict(schema=1, world="test-world", sequence=tick, tick=tick, stats_tick=tick,
                 players=[dict(name="Pilot", force="crew", surface="orbit", x=8, y=-16)],
                 research=[dict(force="crew", current="alien-science", level=3, progress=0.375,
                                queue=["recycling"], packs=[dict(name="stellar-pack", amount=2)])],
                 areas=[dict(force="crew", surface="orbit",
                             chart=dict(x=-64, y=-64, cells="~...." * 57 + "...."),
                             stock=[dict(name="stellar-pack", quality="rare", count=47)],
                             deposits=[dict(name="alien-ore", count=2300)],
                             flows=[dict(name="supercoolant", kind="fluid", made=made, used=4)])])
    if mods:
        frame["mods"] = mods
    temporary = folder / "next"
    temporary.write_text(json.dumps(frame) + "\n", encoding="utf8")
    os.replace(temporary, folder / "fsm-telemetry.json")


def verify(case):
    from playwright.sync_api import sync_playwright

    case.imported()
    case.stop()
    directory = case.root / "script-output"
    directory.mkdir()
    publish(directory, 3600, 999)  # Previous launch. Must not poison this generation.
    case.invoke("dashboard", "serve", case.state, "0", "--telemetry", case.a, "1", directory,
                "--telemetry", case.b, "1", directory, expected=1)
    case.start("--telemetry", case.a, "1", directory)
    guest = case.client()
    case.post(guest, "snapshot", 403)
    case.post(guest, "view", server=case.b)
    with sync_playwright() as runtime:
        browser = runtime.chromium.launch()
        try:
            page = browser.new_page(viewport={"width": 390, "height": 880})
            page.set_default_timeout(12000)
            page.goto(case.base + "/play#map")
            page.get_by_role("button", name="Open viewer").click()
            page.get_by_text("No telemetry", exact=False).wait_for()
            publish(directory, 600, 10)
            page.locator(".pin").wait_for()
            case.assertIn("Pilot", page.locator(".telemetry").inner_text())
            case.assertNotIn("telemetry", case.post(guest, "snapshot", server=case.b)["status"])
            page.get_by_role("link", name="Resources", exact=True).click()
            page.get_by_text("stellar-pack · rare").wait_for()
            page.get_by_text("2300", exact=True).wait_for()
            case.assertTrue(page.evaluate("document.documentElement.scrollWidth <= innerWidth"))
            page.get_by_role("link", name="Research", exact=True).click()
            page.get_by_text("alien-science", exact=True).wait_for()
            case.assertIn("37.5%", page.locator(".study").inner_text())
            page.get_by_text("1   recycling", exact=False).wait_for()
            publish(directory, 1200, 20)
            page.get_by_role("link", name="Production", exact=True).click()
            page.get_by_text("60.0", exact=True).wait_for()
            case.assertTrue(page.evaluate("document.documentElement.scrollWidth <= innerWidth"))
            case.assertEqual(page.locator(".flow svg path").count(), 2)
            # A paused or absent producer cannot leave private live readings visible.
            page.get_by_text("No telemetry", exact=False).wait_for()
            case.assertNotIn("supercoolant", page.locator("body").inner_text())
        finally:
            browser.close()
    with closing(sqlite3.connect(case.state / "manager.sqlite")) as db:
        rows = db.execute("SELECT instance,counters FROM telemetry_points ORDER BY tick").fetchall()
        case.assertEqual([row[0] for row in rows], [case.a, case.a])
        case.assertNotIn("Pilot", str(rows))


@contextmanager
def viewer(case, script=None):
    from playwright.sync_api import sync_playwright

    case.imported()
    case.stop()
    directory = case.root / "expiry"
    directory.mkdir()
    case.start("--telemetry", case.a, "1", directory)
    with sync_playwright() as runtime:
        browser = runtime.chromium.launch()
        try:
            page = browser.new_page()
            page.set_default_timeout(12000)
            if script:
                page.add_init_script(script)
            page.goto(case.base + "/play#map")
            page.get_by_role("button", name="Open viewer").click()
            page.get_by_text("No telemetry", exact=False).wait_for()
            yield page, directory
        finally:
            browser.close()


def wait_until(page, predicate):
    # Chromium can block Playwright's repeated string evaluation under the dashboard CSP.
    for _ in range(160):
        if predicate():
            return
        page.wait_for_timeout(50)
    raise AssertionError("Timed out waiting for telemetry fixture")


def verify_expiry(case, delay=0):
    # Stall after two reports. With delay, the second arrives after expiry.
    script = """
        window.deliveries = 0;
        window.WebSocket = class extends WebSocket {
            constructor(url) {
                super(url);
                this.addEventListener("message", event => {
                    if (!event.isTrusted) return;
                    if (window.deliveries >= 2) {
                        event.stopImmediatePropagation();
                    } else if (JSON.parse(event.data).status?.telemetry) {
                        event.stopImmediatePropagation();
                        setTimeout(() => {
                            window.deliveries++;
                            this.dispatchEvent(new MessageEvent("message", {data: event.data}));
                        }, DELAY);
                    } else {
                        window.ready = true;
                    }
                });
            }
        };
    """.replace("DELAY", str(delay))
    with viewer(case, script) as (page, directory):
        # Publish between heartbeats to leave enough time to observe the pin.
        wait_until(page, lambda: page.evaluate("window.ready"))
        page.wait_for_timeout(700)
        start = time.monotonic()
        publish(directory, 600, 10)
        pin = page.locator(".pin")
        wait_until(page, pin.is_visible)
        wait_until(page, pin.is_hidden)
        elapsed = time.monotonic() - start
        case.assertGreater(elapsed, 5.5)
        case.assertLess(elapsed, 7.0)
        wait_until(page, lambda: page.evaluate("window.deliveries >= 2"))
        case.assertNotIn("Pilot", page.locator("body").inner_text())


def verify_refresh(case):
    with viewer(case) as (page, directory):
        publish(directory, 600, 10)
        page.locator(".pin").wait_for()
        pending = []
        page.route("**/snapshot", lambda route: pending.append((route, route.fetch())), times=1)
        page.get_by_role("button", name="Refresh", exact=True).click()
        wait_until(page, lambda: pending)
        route, response = pending[0]
        case.assertEqual(response.json()["status"]["telemetry"]["tick"], 600)
        publish(directory, 1200, 20)
        heading = page.locator(".telemetry-heading")
        heading.filter(has_text="Tick 1200").wait_for()
        route.fulfill(response=response)
        page.locator('button[aria-disabled="false"]').filter(has_text="Refresh").wait_for()
        case.assertIn("Tick 1200", heading.inner_text(timeout=1000))
        page.wait_for_timeout(2100)
        case.assertEqual(page.locator(".pin").count(), 1)


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description="Publish explicitly synthetic dashboard samples.")
    parser.add_argument("destination", type=Path)
    folder = parser.parse_args().destination
    folder.mkdir(parents=True, exist_ok=False)
    print(f"Writing synthetic snapshots to {folder}. Press Ctrl+C to stop.")
    made = 0
    for sequence in range(1, 1801):
        made += (sequence % 6) + 1
        publish(folder, sequence * 120, made)
        time.sleep(2)
