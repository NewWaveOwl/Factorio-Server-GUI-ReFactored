"""Synthetic discovery records and one-pixel PNGs, no game assets."""
import json
import shutil
import struct
import zipfile
import zlib

from playwright.sync_api import sync_playwright
from compatibility import TARGET, SUFFIX, fingerprint
from fixtures import generate, write_json
from telemetry import publish


def png():
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">2I5B", 1, 1, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes([0, 42, 10, 8]))) + chunk(b"IEND", b""))


def import_icons(case):
    source, lab, cache = case.root / "source", case.root / "lab", case.root / "cache"
    generate(source)
    game = source / "servers/versions/2.1.28"
    binary = game / "bin/x64" / ("factorio" + SUFFIX)
    shutil.copy2(TARGET / "examples" / ("fake_discovery" + SUFFIX), binary)
    (game / "data/base/tile.png").write_bytes(png())
    (game / "data/base/bad.png").write_bytes(b"bad")
    with zipfile.ZipFile(source / "servers/instances/2/mods/example_1.0.0.zip", "a") as mod:
        mod.writestr("example/tile.png", png())
    path = source / "servers/servers.json"
    catalog = json.loads(path.read_text())
    for server in catalog["servers"]:
        server["paths"]["factorio_binary"] = binary.relative_to(source).as_posix()
    write_json(path, catalog)
    case.invoke("import", "--source", source, "--destination", lab)
    for server in ["1", "2"]:
        info = case.invoke("discover", "--source", lab / "ready/snapshot", "--server", server,
                           "--cache", cache, "--trust-game")
        directory = cache / info["slot"]
        raw = directory / json.loads((directory / "current.json").read_text())["directory"]
        dump = {}
        for kind, name, icon in [("technology", "alien-science", "__base__/tile.png"),
                                 ("tool", "stellar-pack", "__example__/tile.png"),
                                 ("resource", "alien-ore", "__base__/tile.png"),
                                 ("fluid", "broken", "__base__/bad.png"),
                                 ("fluid", "escape", "__base__/../base/tile.png")]:
            dump.setdefault(kind, {})[name] = dict(name=name, type=kind, icon=icon)
        write_json(raw / "data-raw-dump.json", dump)
    result = case.invoke("dashboard", "import", lab, case.state, "--cache", cache, "--icons")
    case.a, case.b = result["instances"]


def verify_access(case):
    client = case.client()
    url = case.base + f"/api/v1/{case.a}/icons/0"
    case.assertEqual(client.get(url).status_code, 403)
    case.post(client, "view")
    icons = case.post(client, "snapshot")["icons"]
    case.assertEqual(set(icons), {"technology/alien-science", "resource/alien-ore"})
    response = client.get(url)
    case.assertEqual(response.headers["Content-Type"], "image/png")
    case.assertEqual(struct.unpack(">2I", response.content[16:24]), (24, 24))
    case.assertEqual(client.get(url + "999").status_code, 404)
    case.assertEqual(client.get(url.replace(case.a, case.b)).status_code, 403)
    second = case.admin(case.b)
    other = case.post(second, "snapshot", server=case.b)
    case.assertIn("item/stellar-pack", other["icons"])
    index = other["icons"]["item/stellar-pack"]
    image = second.get(case.base + f"/api/v1/{case.b}/icons/{index}")
    case.assertEqual(image.headers["Content-Type"], "image/png")
    case.assertEqual(image.status_code, 200)


def verify_release(case):
    import_icons(case)
    expected = {f"{id_}.icons.json": (case.state / f"{id_}.icons.json").read_bytes()
                for id_ in (case.a, case.b)}
    (case.state / "orphan.icons.json").write_bytes(b"unrelated")
    for command in ("upgrade", "restore"):
        with case.subTest(command=command):
            source = case.state
            target = case.root / command
            before = fingerprint(source)
            case.invoke("dashboard", command, source, target)
            case.assertEqual(fingerprint(source), before)
            actual = {p.name: p.read_bytes() for p in target.glob("*.icons.json")}
            case.assertEqual(actual, expected)
            for name in expected:
                case.assertFalse((source / name).samefile(target / name))
            case.state = target
            case.start()
            try:
                verify_access(case)
            finally:
                case.stop()


def verify(case):
    import_icons(case)
    directory = case.root / "output"
    directory.mkdir()
    case.start("--telemetry", case.a, "1", directory)
    verify_access(case)
    with sync_playwright() as runtime:
        browser = runtime.chromium.launch()
        try:
            page = browser.new_page()
            page.set_default_timeout(11000)
            page.goto(case.base + "/play#research")
            page.get_by_role("button", name="Open viewer").click()
            page.get_by_text("No telemetry", exact=False).wait_for()
            publish(directory, 600, 10, {"base": "2.1.28"})
            icon = page.locator(".study img")
            icon.wait_for()
            case.assertEqual(icon.evaluate("async img => { await img.decode(); return img.naturalWidth }"), 24)
            publish(directory, 1200, 20, {"base": "2.1.28", "other": "1.0.0"})
            page.locator(".study .fallback").wait_for()
            case.assertEqual(icon.count(), 0)
        finally:
            browser.close()
