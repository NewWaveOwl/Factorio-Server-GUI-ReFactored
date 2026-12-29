"""Opt-in rehearsal. Only use trusted disposable Factorio and mod copies."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess


def exercise(cli, lab, install, pack, version, cap):
    def request(op, **fields):
        result = subprocess.run(
            [cli, "worlds", "--lab", lab, "--trust-game"],
            input=json.dumps(dict(op=op, **fields)), text=True, capture_output=True,
        )
        if result.returncode:
            raise RuntimeError(f"{op} failed. {result.stderr.strip()}")
        print(op, "ok", flush=True)
        return json.loads(result.stdout)

    request("init")
    options = dict(install=str(install), mods=str(pack), version=version, cap_mib=cap)
    server = request("add", **options)["server"]
    other = request("add", **options)["server"]
    catalog = request("discover", server=server)
    controls = catalog["planets"]["nauvis"]
    if not controls:
        raise RuntimeError("empty planet controls")
    print(len(controls), "controls", flush=True)
    draft = dict(planet="nauvis", settings=dict(
        width=0, height=0, starting_area=1, seed=91234, peaceful_mode=False,
        autoplace_controls={next(iter(controls)): dict(frequency=1, size=1)},
    ))
    world = dict(server=server, name="Factory.zip")
    receipt = request("preview", **world, draft=draft)
    request("create", **world, draft=draft, preview=receipt["preview"])
    backup = request("backup", **world)["backup"]
    endpoints = dict(source=server, backup=backup, destination=other)
    action = dict(kind="restore", name="Recovered.zip", **endpoints)
    plan = request("plan", action=action)
    request("apply", action=action, confirmation=plan["confirmation"])
    restored = request("download", server=other, name="Recovered.zip")
    if restored["sha256"] != plan["scope"]["sha256"]:
        raise RuntimeError("restore hash differs")
    result = request("rehearse", **endpoints)
    if result["confirmed_exits"] != 2:
        raise RuntimeError("rehearsal incomplete")
    print("Verified cross-instance recovery, save and restart", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--trust-game", action="store_true", required=True)
    for name in ("cli", "root", "install", "mods"):
        parser.add_argument(name, type=Path)
    parser.add_argument("version")
    parser.add_argument("--cap", type=int, default=0)
    args = parser.parse_args()
    args.root.mkdir()
    game = args.root / "game"
    shutil.copytree(args.install, game)
    exercise(args.cli, args.root / "lab", game, args.mods, args.version, args.cap)
