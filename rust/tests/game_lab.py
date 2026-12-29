"""Opt-in lab for trusted local Factorio copies. Never boot a server or join a game."""
import argparse
import hashlib
import json
import os
import shutil
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

from fixtures import generate, write_json


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def copy_tree(source, destination):
    def check(directory, names):
        for name in names:
            path = Path(directory) / name
            if path.is_symlink() or path.is_junction():
                raise ValueError("linked lab input")
        return []

    shutil.copytree(source, destination, ignore=check, dirs_exist_ok=True)


def stage(root, install, instances):
    generate(root)
    catalog = json.loads((root / "servers/servers.json").read_text())
    for server, instance in zip(catalog["servers"], instances, strict=True):
        paths = server["paths"]
        version = root / paths["version_dir"]
        binary = root / paths["factorio_binary"]
        if server["id"] == "1":
            binary.unlink()
            copy_tree(install, version)
        if os.name == "nt":
            paths["factorio_binary"] += ".exe"
        mods = root / paths["mods_dir"]
        (mods / "mod-list.json").unlink()
        (mods / "example_1.0.0.zip").unlink(missing_ok=True)
        copy_tree(instance / "mods", mods)
        save = max((instance / "saves").glob("*.zip"), key=lambda p: p.stat().st_mtime_ns)
        target = root / paths["saves_dir"] / server["last_save"]
        shutil.copyfile(save, target)
        if digest(save) != digest(target):
            raise ValueError("save changed during copy")
    write_json(root / "servers/servers.json", catalog)
    return catalog["servers"]


def benchmark(root, server, samples):
    paths = server["paths"]
    work = root / paths["root"]
    config = root / paths["config_file"]
    config.write_text(f"[path]\nread-data={root / paths['version_dir'] / 'data'}\n"
                      f"write-data={work}\n", encoding="utf-8")
    save = root / paths["saves_dir"] / server["last_save"]
    command = [root / paths["factorio_binary"], "--config", config,
               "--mod-directory", root / paths["mods_dir"], "--benchmark", save,
               "--benchmark-ticks", "60", "--benchmark-runs", "1"]
    times = []
    for _ in range(samples):
        start = time.perf_counter()
        result = subprocess.run(command, cwd=work, timeout=180, stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT)
        if result.returncode or b"Performed 60 updates" not in result.stdout:
            print("benchmark failed", result.returncode, flush=True)
            raise RuntimeError("check game and mod compatibility")
        times.append(time.perf_counter() - start)
    print(f"server {server['id']} n={samples} p50={statistics.median(times):.3f}s "
          f"p95={sorted(times)[(95*samples+99)//100-1]:.3f}s", flush=True)


def rehearse(manager, source, servers, samples):
    def run(*args):
        result = subprocess.run([manager, *args], capture_output=True, text=True, timeout=600)
        if result.returncode:
            raise RuntimeError(result.stderr[:200])
        return json.loads(result.stdout)

    lab = source.parent
    destination = lab / "candidate"
    command = ["import", "--source", source, "--destination", destination]
    receipt = run(*command)
    ready = destination / "ready/snapshot"
    for server in servers:
        info = run("discover", "--source", ready, "--server", server["id"],
                   "--cache", lab / "catalogs", "--trust-game")
        print("enabled mods", info["enabled_mods"], "prototypes", info["prototypes"], flush=True)
    # Use another copy because benchmark mode writes game logs and settings.
    play = lab / "play"
    copy_tree(ready, play)
    for server in json.loads((play / "servers/servers.json").read_text())["servers"]:
        benchmark(play, server, samples)
    if run(*command) != receipt:
        raise RuntimeError("replay changed the receipt")
    print("Verified source and candidate replay", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("install", type=Path)
    parser.add_argument("instances", nargs=2, type=Path)
    parser.add_argument("--samples", type=int, default=20)
    parser.add_argument("--manager", type=Path, help="also import, discover and verify replay")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as lab:
        source = Path(lab) / "snapshot"
        servers = stage(source, args.install, args.instances)
        if args.manager:
            rehearse(args.manager.resolve(), source, servers, args.samples)
        else:
            for entry in servers:
                benchmark(source, entry, args.samples)
