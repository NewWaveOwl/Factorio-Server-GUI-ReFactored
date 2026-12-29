"""M6 fixtures exercise the real viewer path without installing a game."""
import json
import os
import sqlite3
import time
from contextlib import closing
from pathlib import Path


def publish(folder, tick, made):
    frame = dict(schema=1, world="test-world", sequence=tick, tick=tick, stats_tick=tick,
                 players=[dict(name="Pilot", force="crew", surface="orbit", x=8, y=-16)],
                 research=[dict(force="crew", current="alien-science", level=3, progress=0.375,
                                queue=["recycling"], packs=[dict(name="stellar-pack", amount=2)])],
                 areas=[dict(force="crew", surface="orbit",
                             chart=dict(x=-64, y=-64, cells="~...." * 57 + "...."),
                             flows=[dict(name="supercoolant", kind="fluid", made=made, used=4)])])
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


def verify_expiry(case):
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
            # Pass repeated heartbeats for one sample, then stall the connection
            # without sending a close event or the server's empty status.
            page.add_init_script("""
                window.deliveries = 0;
                window.WebSocket = class extends WebSocket {
                    constructor(url) {
                        super(url);
                        this.addEventListener("message", event => {
                            if (window.deliveries >= 2) {
                                event.stopImmediatePropagation();
                            } else if (JSON.parse(event.data).status?.telemetry) {
                                window.deliveries++;
                            }
                        });
                    }
                };
            """)
            page.goto(case.base + "/play#map")
            page.get_by_role("button", name="Open viewer").click()
            page.get_by_text("No telemetry", exact=False).wait_for()
            start = time.monotonic()
            publish(directory, 600, 10)
            page.locator(".pin").wait_for()
            page.locator(".pin").wait_for(state="detached")
            elapsed = time.monotonic() - start
            case.assertEqual(page.evaluate("window.deliveries"), 2)
            case.assertGreater(elapsed, 5.5)
            case.assertLess(elapsed, 7.0)
            case.assertNotIn("Pilot", page.locator("body").inner_text())
        finally:
            browser.close()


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
