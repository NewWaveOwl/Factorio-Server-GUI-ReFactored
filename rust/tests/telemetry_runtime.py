"""Exercise real M3 ownership and an isolated engine fixture, never a live game."""
from contextlib import contextmanager
import json
import shutil
import subprocess
import time

from compatibility import SUFFIX, TARGET
from fixtures import write_json
from telemetry import publish, wait_until
from worlds import pack


def wait_for(read, predicate, timeout=8):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = read()
        if predicate(result):
            return result
        time.sleep(0.15)
    raise AssertionError("Missing expected runtime transition")


@contextmanager
def bound_runtime(case):
    case.imported()
    case.stop()
    game, mods = case.root / "game", case.root / "mods"
    binary = game / "bin/x64" / ("factorio" + SUFFIX)
    binary.parent.mkdir(parents=True)
    shutil.copy2(TARGET / ("lab-engine" + SUFFIX), binary)
    write_json(game / "data/base/info.json", {"name": "base", "version": "2.1.28"})
    write_json(game / "data/server-settings.example.json", {})
    pack(mods, True)
    config = case.root / "control.json"
    write_json(config, {"one": {"dashboard_instance": case.a, "autostart": True}})
    root = case.root / "runtime"
    instance = root / "one"
    output = instance / "script-output"
    marker = instance / ".runtime-status.json"
    command = [TARGET / "examples" / ("runtime_lab" + SUFFIX), "--trust-game", "--control",
               config, game, root, "0", mods]
    with subprocess.Popen(command, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE) as owner:
        def send(line):
            owner.stdin.write("one " + line + "\n")
            owner.stdin.flush()

        def heartbeat():
            if owner.poll() is not None:
                raise AssertionError(owner.stderr.read())
            return json.loads(marker.read_text()) if marker.is_file() else {}

        try:
            initial = wait_for(heartbeat, lambda h: h.get("state") == "running")
            case.invoke("dashboard", "serve", case.state, "0", "--runtime", case.b, instance, expected=1)
            publish(output, 2400, 999)
            case.start("--runtime", case.a, instance)
            guest = case.client()
            case.post(guest, "view")

            def status():
                return case.post(guest, "snapshot")["status"]

            yield instance, send, heartbeat, status, initial
        finally:
            out, err = owner.communicate("exit\n", timeout=20)
            case.assertEqual(owner.returncode, 0, (out, err))
    case.assertFalse((instance / ".runtime-owner").exists())


def verify(case):
    with bound_runtime(case) as (instance, send, heartbeat, status, initial):
        output = instance / "script-output"

        def reading(tick):
            # A producer continuously writes while the worker observes a new lease.
            def emit():
                publish(output, tick, 123)
                return status().get("telemetry", {})
            return wait_for(emit, lambda t: t.get("tick") == tick)

        case.assertEqual(status()["source"], "rust-runtime")
        case.assertEqual(status()["state"], "running")
        case.assertNotIn("telemetry", status())
        previous = reading(1200)
        case.assertEqual(status()["players"], 1)
        case.assertEqual(status()["players_source"], "telemetry")
        send("restart")
        wait_for(heartbeat, lambda h: h.get("state") == "running" and h["launch"] != initial["launch"])
        case.assertNotIn("telemetry", status())
        fresh = reading(600)
        case.assertGreater(fresh["generation"], previous["generation"])
        case.assertEqual(fresh["ticks"], [600])
        case.assertNotIn(initial["launch"], json.dumps(status()))
        send("save")
        wait_for(lambda: (instance / ".runtime-owner").read_text(), lambda text: " published\n" in text)
        case.assertEqual(status()["state"], "running")
        send("stop")
        stopped = wait_for(status, lambda s: s["state"] == "stopped")
        case.assertGreater(stopped["sampled_ms"], 0)
        case.assertNotIn("telemetry", stopped)
        publish(output, 1800, 999)
        case.assertNotIn("telemetry", status())
    stale = wait_for(status, lambda s: s["state"] == "stale")
    case.assertGreater(stale["sampled_ms"], 0)
    case.assertNotIn("telemetry", stale)


def verify_browser(case):
    from playwright.sync_api import expect, sync_playwright

    with sync_playwright() as runtime:
        browser = runtime.chromium.launch()
        try:
            with bound_runtime(case) as (instance, _, _, status, _):
                page = browser.new_page()
                page.set_default_timeout(8000)
                # Drop subsequent heartbeats without closing the socket. The viewer
                # must expire the delivered reading before its reconnect timeout.
                page.add_init_script("""
                    window.WebSocket = class extends WebSocket {
                        constructor(url) {
                            super(url);
                            this.addEventListener("message", event => {
                                const status = JSON.parse(event.data).status;
                                if (window.reading) event.stopImmediatePropagation();
                                else if (status?.telemetry) window.reading = status;
                            });
                        }
                    };
                """)
                page.goto(case.base + "/play#resources")
                page.get_by_role("button", name="Open viewer").click()
                page.get_by_text("No telemetry", exact=False).wait_for()
                page.wait_for_timeout(1100)
                start = time.monotonic()
                publish(instance / "script-output", 1800, 123)
                page.get_by_text("stellar-pack · rare").wait_for()
                expect(page.locator(".telemetry-heading")).to_contain_text("Tick 1800")
                case.assertGreater(page.evaluate("window.reading.sampled_ms"), 0)
                case.assertGreater(status()["sampled_ms"], 0)
                page.get_by_role("link", name="Overview", exact=True).click()
                count = page.get_by_role("region", name="Players", exact=True).locator("strong")
                expect(count).to_have_text("1")
                wait_until(page, lambda: count.inner_text() == "—")
                elapsed = time.monotonic() - start
                case.assertGreater(elapsed, 5.5)
                case.assertLess(elapsed, 7)
                page.get_by_role("link", name="Resources", exact=True).click()
                page.get_by_text("No telemetry", exact=False).wait_for()
        finally:
            browser.close()
