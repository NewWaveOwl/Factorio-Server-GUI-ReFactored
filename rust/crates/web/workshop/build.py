"""Bundle the local M5 admin UI with the native manager."""
import os
import sys
import shutil
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
WEB = HERE.parent
RUST = WEB.parents[1]
DIST = WEB / "dist/workshop"
TARGET = "wasm32-unknown-unknown"
DIST.mkdir(parents=True, exist_ok=True)
subprocess.run(["cargo", "build", "--example", "workshop", "--locked", "--release",
                "--target", TARGET], cwd=WEB, check=True)
wasm = WEB / "target" / TARGET / "release/examples/workshop.wasm"
subprocess.run(["wasm-bindgen", "--target", "web", "--no-typescript", "--out-dir",
                DIST, wasm], cwd=WEB, check=True)
with (DIST / "workshop.js").open("a", encoding="utf8") as js:
    js.write("\n__wbg_init();\n")
shutil.copyfile(HERE / "index.html", DIST / "index.html")
theme = (WEB / "theme.css").read_text(encoding="utf8")
css = theme[theme.index(":root"):].replace("Titillium,", "system-ui,").replace("Barlow,", "system-ui,")
(DIST / "workshop.css").write_text(css + (HERE / "workshop.css").read_text(encoding="utf8"),
                                    encoding="utf8")
if "--bundle-only" not in sys.argv:
    subprocess.run(["cargo", "build", "--locked", "--release"], cwd=RUST,
                   env={**os.environ, "WORKSHOP_UI": str(DIST)}, check=True)
