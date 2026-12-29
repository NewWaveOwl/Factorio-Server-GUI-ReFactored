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
            CREATE TABLE users (id INTEGER PRIMARY KEY, username TEXT, role TEXT, password TEXT, deleted_at TEXT);
            CREATE TABLE mod_assets (id INTEGER PRIMARY KEY, source_type TEXT,
                                     artifact_path TEXT, deleted_at TEXT, name TEXT, version TEXT);
            CREATE TABLE server_mod_manifests (id INTEGER PRIMARY KEY, server_id TEXT,
                deleted_at TEXT, settings_data BLOB, settings_source TEXT);
            CREATE TABLE server_mod_manifest_items (id INTEGER PRIMARY KEY,
                server_mod_manifest_id INTEGER, mod_asset_id INTEGER, deleted_at TEXT,
                enabled BOOLEAN, to_delete BOOLEAN);
            CREATE TABLE mod_presets (id INTEGER PRIMARY KEY, name TEXT, deleted_at TEXT);
            CREATE TABLE mod_preset_items (id INTEGER PRIMARY KEY, mod_preset_id INTEGER,
                mod_asset_id INTEGER, enabled BOOLEAN, deleted_at TEXT);
            INSERT INTO users VALUES (3, 'removed', 'admin', '', '2023-01-01');
            INSERT INTO mod_assets VALUES (1, 'upload', 'data/mods/example.zip', NULL,'example','1.0.0');
            INSERT INTO mod_assets VALUES (2, 'dlc', '', NULL,'synthetic-dlc','2.1.28');
            INSERT INTO server_mod_manifests VALUES (1, '2', NULL, X'00ABCD', 'preserve');
            INSERT INTO server_mod_manifest_items VALUES (1, 1, 1, NULL, 1, 0);
            INSERT INTO mod_presets VALUES (1,'example preset',NULL);
            INSERT INTO mod_preset_items VALUES (1,1,1,0,NULL);
        """)
        # Generated with the Go manager's base64-wrapped bcrypt format for SECRET.
        password = "JDJhJDA0JE4xNjN5WkU4eVVCTDZoc0YuM1pSNWU4NHR3d2lQWENic1EudFVGNUlEbHZ4eUZlVFJDb2xx"
        db.execute("INSERT INTO users VALUES (7, 'owner', 'admin', ?, NULL)", (password,))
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
    write_json(root / paths["base_mod_dir"] / "info.json", {"name": "base", "version": version})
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
    (root / servers[1]["paths"]["mods_dir"] / "example_1.0.0.zip").write_bytes(
        (root / "data/mods/example.zip").read_bytes())
    database(root / "data/sqlite.db")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    generate(parser.parse_args().destination)
