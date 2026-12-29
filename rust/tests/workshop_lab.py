"""Opt-in M5 rehearsal with trusted, local vanilla and modded 2.1.28 copies."""
import argparse
import json
import tempfile
from pathlib import Path

from game_lab import benchmark, copy_tree, stage
from workshop_client import Client, MANAGER, ROOT


def rehearse(root, install, instances):
    source = root / "source"
    servers = stage(source, install, instances)
    lab = root / "workshop"
    client = Client(lab, source, ROOT / "target/release" / MANAGER.name)
    try:
        for server in servers:
            sid = server["id"]
            file = server["last_save"]
            before = client.view(sid)["installed"]
            save = client.command("save", sid, name=file)
            enabled = {k: p for k, p in before["mods"].items() if p["enabled"]}
            if enabled != save["mods"]:
                raise ValueError("provide matching game, save and installed mod versions")
            # Rebuild the modded world after a vanilla-only deployment.
            if sid == "2":
                client.command("clear", sid)
                assert client.command("apply", sid)["catalog"]["enabled_mods"] == 1
            client.command("sync_save", sid, name=file)
            result = client.command("apply", sid)["catalog"]
            assert result["enabled_mods"] == len(enabled)
            print("server", sid, len(enabled), "enabled,", result["prototypes"], "prototypes", flush=True)
        one = client.view("1")["catalog"]
        rows = client.command("settings", "2")
        print(len(rows), "mod settings", flush=True)
        if instances[1].joinpath("mods/mod-settings.dat").is_file():
            entry = next(row for row in rows if row["declaration"]["type"] == "bool-setting"
                         and row["declaration"]["setting_type"] == "startup"
                         and isinstance(row["value"], bool))
            name = entry["declaration"]["name"]
            client.command("setting", "2", name=name, scope="startup", value=not entry["value"])
            client.command("apply", "2")
            updated = client.command("settings", "2")
            assert next(r for r in updated if r["declaration"]["name"] == name)["value"] != entry["value"]
            client.command("rollback", "2")
            assert client.view("2")["installed"]["settings"] == before["settings"]
            assert client.view("1")["catalog"] == one
        play = root / "play"
        copy_tree(lab / "snapshot", play)
        for server in json.loads((play / "servers/servers.json").read_text())["servers"]:
            benchmark(play, server, 1)
    finally:
        client.stop()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("install", type=Path)
    parser.add_argument("instances", nargs=2, type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        rehearse(Path(temp), args.install, args.instances)
