"""Compare a private journey.lua server log with captured, complete exporter frames."""
import argparse
import json
import time
from pathlib import Path


def verify(frame, reference):
    tick = reference["tick"]
    if frame["tick"] != tick or frame["stats_tick"] != tick:
        raise ValueError(f"Mismatched statistics tick at {tick}")
    player, = frame["players"]
    research, = (r for r in frame["research"] if r["force"] == player["force"])
    area, = (a for a in frame["areas"] if a["force"] == player["force"]
             and a["surface"] == player["surface"])
    chart = area["chart"]
    flows = {(row["kind"], row["name"]): row for row in area["flows"]}
    iron = flows.get(("item", "iron-plate"), {})
    deposits = {row["name"]: row["count"] for row in area["deposits"]}
    actual = dict(surface=player["surface"], x=player["x"], y=player["y"],
                  made=iron.get("made", 0), used=iron.get("used", 0),
                  water=flows.get(("fluid", "water"), {}).get("made", 0),
                  iron=deposits.get("iron-ore"), research=research.get("current"))
    for field, value in actual.items():
        if value != reference.get(field):
            raise ValueError(f"{field} mismatch at {tick}")
    # With one client, the snapped physical location must be the central sample.
    for axis in ("x", "y"):
        if chart[axis] + 64 != player[axis] // 8 * 8:
            raise ValueError(f"Chart origin mismatch at {tick}")
    cell = chart["cells"][144]
    if cell != "?" and cell != reference["center"]:
        raise ValueError(f"Terrain mismatch at {tick}")
    return cell != "?"


def capture(directory, frames, seconds):
    """Record complete statistics snapshots and check the first cross-surface frame."""
    frames.mkdir(parents=True, exist_ok=False)
    source = directory / "fsm-telemetry.json"
    deadline = time.monotonic() + seconds
    last = None
    while time.monotonic() < deadline:
        time.sleep(.2)
        try:
            data = source.read_bytes()
            if not data.endswith(b"\n"):
                continue
            frame = json.loads(data)
        except (FileNotFoundError, PermissionError, json.JSONDecodeError):
            continue
        if not frame.get("players") or frame["tick"] == last:
            continue
        last = frame["tick"]
        player, = frame["players"]
        if not any(area["surface"] == player["surface"] and area["force"] == player["force"]
                   for area in frame["areas"]):
            raise ValueError(f"Missing player area at {last}")
        if last % 600 == 0:
            (frames / f"frame-{last}.json").write_bytes(data)


def check(log, frames):
    references = {}
    for line in log.read_text(encoding="utf8", errors="replace").splitlines():
        if "M6 reference " in line:
            ref = json.loads(line.partition("M6 reference ")[2])
            references[ref["tick"]] = ref
    charted = {}
    checked = 0
    for path in frames.glob("frame-*.json"):
        frame = json.loads(path.read_bytes())
        ref = references[frame["tick"]]
        if verify(frame, ref):
            charted[ref["stage"]] = ref["surface"]
        checked += 1
    missing = {"joined", "away", "respawned"} - charted.keys()
    if missing:
        raise ValueError(f"Missing charted stages {sorted(missing)}")
    if charted["joined"] == charted["away"]:
        raise ValueError("Travel did not change surfaces")
    print(f"{checked} matching snapshots with all three stages charted")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("frames", type=Path)
    parser.add_argument("--capture", type=Path, help="Private test server script-output directory")
    parser.add_argument("--seconds", type=int, default=120)
    args = parser.parse_args()
    if args.capture:
        capture(args.capture, args.frames, args.seconds)
    check(args.log, args.frames)
