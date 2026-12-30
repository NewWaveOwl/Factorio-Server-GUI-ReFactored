"""Opt-in benchmark. Inputs must be trusted copies. No live game or manager required."""
import argparse
import json
import os
import shutil
import subprocess
from pathlib import Path
from statistics import median


def timings(log, warmup, ticks):
    """Read Factorio's verbose whole-update times in nanoseconds, in tick order."""
    column = None
    samples = []
    for line in log.splitlines():
        if line.startswith("tick,"):
            column = line.split(",").index("wholeUpdate")
        elif column is not None and line.startswith("t") and line[1:2].isdigit():
            fields = line.split(",")
            if fields[0] != f"t{len(samples)}":
                raise ValueError("Out-of-order benchmark ticks")
            samples.append(int(fields[column]))
    if len(samples) != warmup + ticks:
        raise ValueError(f"Expected {warmup + ticks} updates, got {len(samples)}")
    ordered = sorted(samples[warmup:])
    if not ordered or ordered[0] <= 0:
        raise ValueError("Missing or invalid whole-update time")
    p95_ns = ordered[(95 * ticks - 1) // 100]
    return {"updates": ticks, "median_ms": median(ordered) / 1e6,
            "p95_ns": p95_ns, "p95_ms": p95_ns / 1e6}


def exceeds_target(baseline_ns, export_ns):
    return export_ns * 100 > baseline_ns * 105


def benchmark(args):
    root = args.destination.resolve()
    game = args.install.resolve()
    if root.is_relative_to(args.mods.resolve()) or root.is_relative_to(game):
        raise ValueError("Use a new destination outside the installation and mod directory")
    if args.ticks < 120 or args.warmup < 0:
        raise ValueError("Allow at least one exporter interval")
    if args.enforce and (args.warmup < 3600 or args.ticks < 108000):
        raise ValueError("Acceptance requires 3,600 warm-up and 108,000 measured ticks")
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
    results = {}
    for phase in ["baseline", "export"]:
        if phase == "export":
            source = Path(__file__).resolve().parents[1] / "factorio-mod/fsm-telemetry_0.2.0"
            shutil.copytree(source, mods / source.name)
            entries["mods"].append({"name": "fsm-telemetry", "enabled": True})
            listing.write_text(json.dumps(entries), encoding="utf8")
        command = [binary, "--config", config, "--mod-directory", mods,
                   "--benchmark", world, "--benchmark-ticks", str(args.ticks + args.warmup),
                   "--benchmark-runs", "1", "--benchmark-verbose", "all"]
        proc = subprocess.run(command, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                              timeout=args.timeout)
        (root / f"{phase}.log").write_bytes(proc.stdout)
        log = proc.stdout.decode(errors="replace")
        for line in log.splitlines():
            if "avg:" in line or "Error" in line or "Loading mod fsm-" in line:
                print(phase, line[:220])
        proc.check_returncode()
        if (b"__fsm-telemetry__/control.lua" in proc.stdout) != (phase == "export"):
            raise RuntimeError("Unexpected exporter activation")
        results[phase] = timings(log, args.warmup, args.ticks)
        print(phase, results[phase], flush=True)
    baseline = results["baseline"]["p95_ns"]
    export = results["export"]["p95_ns"]
    delta = 100 * (export - baseline) / baseline
    results.update(warmup=args.warmup, p95_change_percent=delta)
    (root / "summary.json").write_text(json.dumps(results, indent=2), encoding="utf8")
    print(f"p95 change {delta:+.2f}%")
    if args.enforce and exceeds_target(baseline, export):
        raise SystemExit("Exporter exceeded the 5% p95 target")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("install", "save", "mods", "destination"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--ticks", type=int, default=3600)
    parser.add_argument("--warmup", type=int, default=0)
    parser.add_argument("--timeout", type=int, default=3600, help="Seconds per run")
    parser.add_argument("--enforce", action="store_true", help="Fail above 5% p95 overhead")
    benchmark(parser.parse_args())
