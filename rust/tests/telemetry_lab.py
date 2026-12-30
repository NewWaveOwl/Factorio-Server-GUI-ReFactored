"""Opt-in benchmark. Inputs must be trusted copies. No live game or manager required."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess


def benchmark(args):
    root = args.destination.resolve()
    game = args.install.resolve()
    if root.is_relative_to(args.mods.resolve()) or root.is_relative_to(game):
        raise ValueError("Use a new destination outside the installation and mod directory")
    if args.ticks < 120:
        raise ValueError("Allow at least one exporter interval")
    root.mkdir(parents=True, exist_ok=False)
    binary = game / "bin/x64" / ("factorio.exe" if os.name == "nt" else "factorio")
    mods = root / "mods"
    shutil.copytree(args.mods, mods)
    world = root / "World.zip"
    shutil.copyfile(args.save, world)
    config = root / "config.ini"
    config.write_text(f"[path]\nread-data={game / 'data'}\nwrite-data={root}\n", encoding="utf8")
    listing = mods / "mod-list.json"
    entries = json.loads(listing.read_text(encoding="utf8"))
    if any(m["name"] == "fsm-telemetry" for m in entries["mods"]):
        raise ValueError("Use a baseline copy without the exporter")
    print(f'{world.stat().st_size} bytes, {sum(m["enabled"] for m in entries["mods"])} enabled mods')
    for phase in ["baseline", "export"]:
        if phase == "export":
            source = Path(__file__).resolve().parents[1] / "factorio-mod/fsm-telemetry_0.2.0"
            shutil.copytree(source, mods / source.name)
            entries["mods"].append({"name": "fsm-telemetry", "enabled": True})
            listing.write_text(json.dumps(entries), encoding="utf8")
        command = [binary, "--config", config, "--mod-directory", mods,
                   "--benchmark", world, "--benchmark-ticks", str(args.ticks),
                   "--benchmark-runs", "1"]
        proc = subprocess.run(command, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                              timeout=240)
        (root / f"{phase}.log").write_bytes(proc.stdout)
        for line in proc.stdout.decode(errors="replace").splitlines():
            if "avg:" in line or "Error" in line or "Loading mod fsm-" in line:
                print(phase, line[:220])
        proc.check_returncode()
        if phase == "export":
            assert b"__fsm-telemetry__/control.lua" in proc.stdout


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("install", "save", "mods", "destination"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--ticks", type=int, default=3600)
    benchmark(parser.parse_args())
