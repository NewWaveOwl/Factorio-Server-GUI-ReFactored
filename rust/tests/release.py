"""Install just the archive in a fresh path. No game, database or account from the host."""
import csv
import hashlib
import re
import urllib.error
import http.cookiejar
import json
import os
from pathlib import Path
import secrets
import sqlite3
from contextlib import closing
import shutil
import subprocess
import tempfile
import time
import urllib.request
import uuid

from fixtures import generate
from workshop_client import Client

ROOT = Path(__file__).resolve().parents[1]
WINDOWS = os.name == "nt"
EXE = "refactored.exe" if WINDOWS else "refactored"


def sha(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()


def unpack(folder):
    suffix = "windows-x64.zip" if WINDOWS else "linux-x64.tar.gz"
    archive = ROOT / "target/candidate" / ("refactored-" + suffix)
    assert sha(archive) == Path(str(archive) + ".sha256").read_text().split()[0]
    shutil.unpack_archive(archive, folder, **({} if WINDOWS else {"filter": "data"}))
    manifest = json.loads((folder / "manifest.json").read_text())
    for name, digest in manifest["files"].items():
        assert sha(folder / name) == digest, name
    assert manifest["revision"] in subprocess.check_output([folder / EXE, "--version"], text=True)
    assert not list(folder.glob("*.sqlite"))


def exercise(base, init, password, first):
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}),
                                          urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
    for route in ["/play", "/servers", "/refactored_web.js", "/refactored_web_bg.wasm", "/live.css"]:
        with opener.open(base + route, timeout=10) as response:
            content = response.read()
            assert content and (not route.endswith("wasm") or content.startswith(b"\0asm"))
            if route in ("/play", "/servers"):
                assert b'rel="icon"' in content and b'href="assets/ReMonitorFlat.svg"' in content
    for route in ("/assets/ReMonitorFlat.svg", "/favicon.ico"):
        with opener.open(base + route, timeout=10) as response:
            assert response.headers.get_content_type() == "image/svg+xml"
            assert response.read() == (ROOT / "crates/web/assets/ReMonitorFlat.svg").read_bytes()
    instance, = init["instances"]

    def post(action, **body):
        req = urllib.request.Request(base + f"/api/v1/{instance}/{action}", json.dumps(body).encode(),
                                     {"X-Refactored": "1", "Origin": base, "Content-Type": "application/json"})
        with opener.open(req, timeout=15) as response:
            return json.load(response)

    if first:
        post("setup", setup_key=init["setup_key"], username="operator", new_password=password, confirm=password)
    assert post("login", username="operator", password=password)["signed_in"]
    assert post("snapshot")["role"] == "owner"
    assert post("diagnostics")["events"]


def routes(base):
    docs = ROOT.parent / "docs"
    with (docs / "rust-route-inventory.csv").open(encoding="utf-8-sig") as file:
        rows = list(csv.DictReader(file))
    matrix = (docs / "rust-release-routes.md").read_text(encoding="utf8")
    names = re.findall(r"`(\w+)`", matrix)
    assert len(names) == len(set(names)) == 133
    assert sorted(names) == sorted(row["Go route"] for row in rows)
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    # Supply valid origin headers so the request reaches the router.
    for row in rows:
        path = re.sub(r"\{[^}]+\}", "en", row["Go path"])
        req = urllib.request.Request(base + path, method=row["Go method"],
                                     headers={"Origin": base, "X-Refactored": "1"})
        try:
            with opener.open(req, timeout=10) as response:
                status = response.status
        except urllib.error.HTTPError as error:
            status = error.code
            error.close()
        allowed = row["Go route"] in {"LocalesList", "LocalesTemplate", "LocalesGet"}
        assert status in ((200,) if allowed else (404, 405)), (row["Go route"], status)


def native(root, folder):
    if WINDOWS:
        from snapshot_windows import exercise_snapshot
        exercise_snapshot(root, folder / "Snapshot.ps1")
    state = root / "account state"
    cli = folder / EXE
    password = secrets.token_hex(16)

    def dashboard(*args):
        return json.loads(subprocess.check_output([cli, "dashboard", *args], cwd=root, timeout=20))

    init = dashboard("init", state)
    assert dashboard("check", state)["integrity"] == "ok"
    for index, name in enumerate(("original", "upgrade", "restore")):
        if index == 1:
            # Pre-M7 profiles did not have a locales field. Keep the old password
            # and instance ID so login after upgrade checks actual compatibility.
            with closing(sqlite3.connect(state / "manager.sqlite")) as db:
                with db:
                    db.execute("UPDATE instances SET profile=json_remove(profile, '$.locales')")
        if index:
            dest = root / name
            dashboard(name, state, dest)
            state = dest
        env = dict(os.environ, REFACTORED_STATE=str(state), REFACTORED_PORT="0")
        launcher = folder / ("start.cmd" if WINDOWS else "start.sh")
        if not WINDOWS and index == 2:
            env.update(REFACTORED_LOADER="/lib64/ld-linux-x86-64.so.2",
                       REFACTORED_LIBRARY_PATH="/lib/x86_64-linux-gnu")
        proc = subprocess.Popen([launcher], env=env, cwd=root, text=True, stdout=subprocess.PIPE)
        try:
            url = proc.stdout.readline().strip()
            assert url.startswith("http://127.0.0.1:"), url
            if index == 0:
                routes(url)
            exercise(url, init, password, index == 0)
        finally:
            if WINDOWS and proc.poll() is None:
                subprocess.run(["taskkill", "/pid", str(proc.pid), "/t", "/f"], check=True,
                               stdout=subprocess.DEVNULL)
            elif proc.poll() is None:
                proc.terminate()
            proc.wait(timeout=15)
    # The original installation remains usable for rollback.
    dashboard("check", root / "account state")
    source = root / "source"
    generate(source)
    workshop = Client(root / "lab", source, cli)
    try:
        assert workshop.request("/workshop_bg.wasm", token=False, raw=True).startswith(b"\0asm")
    finally:
        workshop.stop()
    print("Verified archive, launcher, browser assets, sign-in, upgrade and restore")


def docker(folder):
    name = "m7-" + uuid.uuid4().hex
    image = name + ":test"
    password = secrets.token_hex(16)

    def run(*args):
        return subprocess.check_output(["docker", *args], text=True, timeout=180).strip()

    run("build", "-t", image, str(folder))
    run("volume", "create", name)
    common = ["run", "--rm", "--volume", name + ":/data"]
    try:
        init = json.loads(run(*common, image, "dashboard", "init", "/data/state"))
        for index, state in enumerate(("state", "state", "upgraded", "restored")):
            if index >= 2:
                op, source = ("upgrade", "state") if index == 2 else ("restore", "upgraded")
                run(*common, image, "dashboard", op, "/data/" + source, "/data/" + state)
            container = run(*common, "--detach", "--network", "host", "--read-only", image,
                            "dashboard", "serve", "/data/" + state, "0")
            try:
                for _ in range(50):
                    url = run("logs", container)
                    if url.startswith("http://127.0.0.1:"):
                        break
                    time.sleep(.1)
                assert url.startswith("http://127.0.0.1:")
                exercise(url, init, password, index == 0)
            finally:
                run("stop", container)
        print("Verified container recreation, upgrade and restore on one volume")
    finally:
        run("volume", "rm", name)
        run("image", "rm", image)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="ReFactored test ") as temp:
        root = Path(temp)
        install = root / "new installation"
        unpack(install)
        native(root, install)
        if os.environ.get("TEST_DOCKER") == "1":
            docker(install)
