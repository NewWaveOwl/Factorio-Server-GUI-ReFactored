"""Exercise real M3 ownership and an isolated engine fixture, never a live game."""
import json
import shutil
import subprocess
import time

from compatibility import SUFFIX, TARGET
from fixtures import write_json
from telemetry import publish
from worlds import pack


def wait_for(read, predicate, timeout=8):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = read()
        if predicate(result):
            return result
        time.sleep(0.15)
    raise AssertionError("Missing expected runtime transition")


def verify(case):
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
            case.assertNotIn("telemetry", stopped)
            publish(output, 1800, 999)
            case.assertNotIn("telemetry", status())
        finally:
            out, err = owner.communicate("exit\n", timeout=20)
            case.assertEqual(owner.returncode, 0, (out, err))
    case.assertFalse((instance / ".runtime-owner").exists())
    stale = wait_for(status, lambda s: s["state"] == "stale")
    case.assertNotIn("telemetry", stale)
