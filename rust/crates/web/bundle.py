"""Build the standalone M2 preview. Run with a matching wasm-bindgen CLI."""
from pathlib import Path
import shutil
import subprocess

ROOT = Path(__file__).resolve().parent
DIST = ROOT / "dist"
TARGET = "wasm32-unknown-unknown"


def build():
    subprocess.run(
        ["cargo", "build", "--release", "--locked", "--target", TARGET, "--target-dir", "target"],
        cwd=ROOT, check=True,
    )
    wasm = ROOT / "target" / TARGET / "release" / "refactored-web.wasm"
    subprocess.run(
        ["wasm-bindgen", "--target", "web", "--no-typescript",
         "--out-name", "refactored_web", "--out-dir", DIST, wasm],
        cwd=ROOT, check=True,
    )
    for file in ["index.html", "theme.css", "components.css", "overview.css", "dashboard.css", "live.css", "console.css", "generator.css", "content.css"]:
        shutil.copyfile(ROOT / file, DIST / file)
    shutil.copytree(ROOT / "assets", DIST / "assets", dirs_exist_ok=True)


if __name__ == "__main__":
    build()
