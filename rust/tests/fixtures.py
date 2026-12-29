"""Generate a portable, synthetic two-instance snapshot in a new directory."""
import argparse
import json
import sqlite3
import zipfile
from contextlib import closing
from pathlib import Path

SECRET = "synthetic-do-not-print"


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2), encoding="utf-8")


def database(path):
    with closing(sqlite3.connect(path)) as db:
        db.executescript("""
            CREATE TABLE users (username TEXT, password TEXT, deleted_at TEXT);
            CREATE TABLE mod_assets (id INTEGER PRIMARY KEY, source_type TEXT,
                                     artifact_path TEXT, deleted_at TEXT);
            CREATE TABLE server_mod_manifests (id INTEGER PRIMARY KEY,
                                               server_id TEXT, deleted_at TEXT);
            CREATE TABLE server_mod_manifest_items (
                server_mod_manifest_id INTEGER, mod_asset_id INTEGER, deleted_at TEXT);
            INSERT INTO users VALUES ('removed', '', '2023-01-01');
            INSERT INTO mod_assets VALUES (1, 'upload', 'data/mods/example.zip', NULL);
            INSERT INTO mod_assets VALUES (2, 'dlc', '', NULL);
            INSERT INTO server_mod_manifests VALUES (1, '2', NULL);
            INSERT INTO server_mod_manifest_items VALUES (1, 1, NULL);
        """)
        db.execute("INSERT INTO users VALUES ('owner', ?, NULL)", (SECRET,))
        db.commit()


def instance(root, number, world, modded):
    base = f"servers/instances/{number}"
    version = "2.1.28"
    directory = f"servers/versions/{version}"
    paths = {
        "root": base,
        "version_dir": directory,
        "factorio_binary": f"{directory}/bin/x64/factorio",
        "base_mod_dir": f"{directory}/data/base",
        "saves_dir": f"{base}/saves",
        "mods_dir": f"{base}/mods",
        "mod_pack_dir": f"{base}/mod_packs",
        "config_dir": f"{base}/config",
        "config_file": f"{base}/config/config.ini",
        "settings_file": f"{base}/config/server-settings.json",
        "admin_file": f"{base}/config/server-adminlist.json",
        "logs_dir": f"{base}/logs",
        "console_log_file": f"{base}/logs/factorio-server-console.log",
        "factorio_log": f"{base}/logs/factorio-current.log",
        "mod_settings_dat": f"{base}/mods/mod-settings.dat",
        "backups_dir": f"data/backups/{number}",
        "backup_schedule_file": f"data/backups/{number}/backup-schedule.json",
    }
    binary = root / paths["factorio_binary"]
    binary.parent.mkdir(parents=True, exist_ok=True)
    binary.write_bytes(b"placeholder only")
    (root / paths["base_mod_dir"]).mkdir(parents=True, exist_ok=True)
    write_json(root / paths["settings_file"], {"game_password": SECRET})
    mods = [{"name": "base", "enabled": True}]
    if modded:
        mods.append({"name": "example", "enabled": True})
    write_json(root / paths["mods_dir"] / "mod-list.json", {"mods": mods})
    saves = root / paths["saves_dir"]
    saves.mkdir()
    with zipfile.ZipFile(saves / world, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("world/level.dat", f"synthetic level {number}")
    return {
        "id": str(number), "version": version, "paths": paths, "last_save": world,
        "port": 34196 + number, "rcon_port": 45000 + number, "rcon_pass": SECRET,
    }


def generate(root):
    root.mkdir(parents=True, exist_ok=False)
    write_json(root / "conf.json", {
        "servers_root": "servers", "fsm_data_dir": "data",
        "sq_lite_database_file": "data/sqlite.db", "cookie_encryption_key": SECRET,
    })
    servers = [instance(root, 1, "A.zip", False), instance(root, 2, "B.zip", True)]
    write_json(root / "servers/servers.json", {"version": 1, "next_id": 3, "servers": servers})
    (root / "data/mods").mkdir(parents=True)
    with zipfile.ZipFile(root / "data/mods/example.zip", "w") as archive:
        archive.writestr("example/info.json", '{"name":"example","version":"1.0.0"}')
    database(root / "data/sqlite.db")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    generate(parser.parse_args().destination)
