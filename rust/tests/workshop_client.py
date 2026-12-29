"""Local-only review client. Never print the ephemeral admin capability."""
import json
import os
import subprocess
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MANAGER = ROOT / "target/debug" / ("refactored.exe" if os.name == "nt" else "refactored")


class Client:
    def __init__(self, lab, source=None, manager=MANAGER):
        args = [manager, "workshop"]
        if source:
            args.extend(["--source", source])
        self.process = subprocess.Popen([*args, "--lab", lab, "--trust-game"],
                                        stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        address = self.process.stdout.readline().strip()
        if "/#" not in address:
            error = self.process.stderr.read()[:300]
            self.stop()
            raise RuntimeError(error)
        self.url, self.token = address.split("/#")

    def stop(self):
        if self.process.poll() is None:
            self.process.terminate()
        self.process.wait(timeout=15)
        self.process.stdout.close()
        self.process.stderr.close()

    def request(self, path, data=None, expected=200, token=True, raw=False):
        headers = {"X-Workshop": self.token} if token else {}
        if isinstance(data, dict):
            headers["Content-Type"] = "application/json"
            data = json.dumps(data).encode()
        req = urllib.request.Request(self.url + path, data, headers)
        try:
            with urllib.request.urlopen(req, timeout=480) as response:
                status, body = response.status, response.read()
        except urllib.error.HTTPError as error:
            status, body = error.code, error.read()
        if status != expected:
            raise AssertionError((path.split("/")[1], status, body[:180]))
        if raw or expected != 200:
            return body
        return json.loads(body)

    def view(self, server="1"):
        return self.request("/api/servers/" + server)

    def command(self, action, server="1", expected=200, **params):
        revision = params.pop("revision", None)
        if revision is None:
            revision = self.view(server)["revision"]
        return self.request("/api/command", dict(action=action, server=server,
                                                revision=revision, **params), expected)
