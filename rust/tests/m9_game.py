"""Opt-in end-to-end rehearsal using a trusted Factorio 2.1.28 headless copy."""
import argparse
import shutil
import time
import unittest
from pathlib import Path

from compatibility import SUFFIX
from dashboard import Dashboard
from fixtures import SECRET, write_json


def stage(game, mods):
    shutil.copytree(installation / "data", game / "data", dirs_exist_ok=True)
    binary = Path("bin/x64") / ("factorio" + SUFFIX)
    shutil.copy2(installation / binary, game / binary)
    write_json(mods / "labmod/info.json", dict(name="labmod", title="M9 local test",
                                               version="1.0.0", factorio_version="2.1", author="lab"))
    (mods / "labmod/settings.lua").write_text(
        'data:extend({{type="bool-setting",name="lab-toggle",setting_type="startup",default_value=true}})')


class Game(Dashboard):
    def test_scenario_server(self):
        self.stage_host(content=stage)
        admin = self.launch_host()
        vanilla = self.world(admin, "discover", new_server=True, vanilla=True)["catalog"]
        self.assertIn("base/pvp", [row["id"] for row in vanilla["scenarios"] if row["multiplayer"]])
        options = dict(new_server=True, pack=dict(base="2.1.28", labmod="1.0.0"))
        options["startup"] = {"lab-toggle": False}
        info = self.world(admin, "discover", **options)["catalog"]
        row = next(r for r in info["startup"] if r["declaration"]["name"] == "lab-toggle")
        self.assertFalse(row["value"])

        request = dict(self.draft(), **options)
        request.pop("name")
        preview = self.world(admin, "preview", **request)
        code = self.world(admin, "export", preview=preview["preview"], **request)["exchange"]
        replay = self.world(admin, "preview", exchange=code, **request)
        self.assertEqual(preview["image"], replay["image"])

        request["scenario"] = "base/pvp"
        scenario = self.world(admin, "preview", **request)
        request.update(name="Test", port=self.post(admin, "snapshot")["worlds"]["next_port"],
                       username="second", password=SECRET, confirm=SECRET,
                       game_password="private-game", players=8, memory=0)
        self.a = self.world(admin, "create", preview=scenario["preview"], **request)["instance"]
        owner = self.client()
        self.post(owner, "login", username="second", password=SECRET)
        self.host_control(owner, "start", "running")
        try:
            time.sleep(6)
            status = self.post(owner, "snapshot")["status"]
            self.assertEqual(status["players"], 0)
            self.assertGreater(status["memory_mib"], 0)
            self.assertGreaterEqual(status["cpu_percent"], 0)
            self.assertGreater(status["uptime_seconds"], 0)
        finally:
            self.host_control(owner, "stop", "stopped")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--trust-game", type=Path, required=True)
    installation = parser.parse_args().trust_game.resolve(strict=True)
    result = unittest.TextTestRunner(verbosity=2).run(Game("test_scenario_server"))
    raise SystemExit(not result.wasSuccessful())
