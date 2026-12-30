"""Produce a private review archive for the native host. Never publish."""
import hashlib
import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
WEB = ROOT / "crates/web"
OUT = ROOT / "target/candidate"
WINDOWS = sys.platform == "win32"
NAME = "refactored.exe" if WINDOWS else "refactored"


def sha(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def build():
    if platform.machine().lower() not in ("amd64", "x86_64") or sys.platform not in ("win32", "linux"):
        raise SystemExit("Build on Windows x64 or Linux x64")
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    if subprocess.run(["git", "diff", "--quiet", "HEAD", "--", "."], cwd=ROOT).returncode:
        revision += "-dirty"
    env = dict(os.environ, REFACTORED_REVISION=revision, WORKSHOP_UI=str(WEB / "dist/workshop"))
    for command in ([sys.executable, WEB / "bundle.py"],
                    [sys.executable, WEB / "workshop/build.py", "--bundle-only"],
                    ["cargo", "build", "--release", "--locked", "--features", "dashboard", "--bin", "refactored"]):
        subprocess.run(command, cwd=ROOT, env=env, check=True)
    OUT.mkdir(exist_ok=True)
    system = "windows" if WINDOWS else "linux"
    with tempfile.TemporaryDirectory(dir=OUT) as temp:
        folder = Path(temp)
        files = [ROOT / "target/release" / NAME, ROOT.parent / "LICENSE.md", ROOT / "RELEASE.md", ROOT / "CUTOVER.md",
                 ROOT / "crates/runtime/README.md", ROOT / "DASHBOARD.md", ROOT / "WORKSHOP.md", ROOT / "WORLDS.md", ROOT / "TELEMETRY.md",
                 *sorted((WEB / "assets").glob("*-LICENSE.txt"))]
        if WINDOWS:
            files.extend([HERE / "start.cmd", HERE / "Snapshot.ps1"])
        else:
            files.extend(HERE / n for n in ("start.sh", "refactored.service", "Dockerfile"))
        for file in files:
            shutil.copy2(file, folder / file.name)
        if not WINDOWS:
            (folder / "start.sh").chmod(0o755)
        for exporter in (ROOT / "factorio-mod").iterdir():
            if exporter.is_dir():
                shutil.make_archive(str(folder / exporter.name), "zip", exporter.parent, exporter.name)
        manifest = dict(revision=revision, platform=system, architecture="x86_64",
                        files={file.name: sha(file) for file in sorted(folder.iterdir())})
        (folder / "manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf8")
        archive = Path(shutil.make_archive(str(OUT / f"refactored-{system}-x64"),
                                           "zip" if WINDOWS else "gztar", folder))
        archive.with_name(archive.name + ".sha256").write_text(f"{sha(archive)}  {archive.name}\n", encoding="ascii")
        print(archive, sha(archive))


if __name__ == "__main__":
    build()
