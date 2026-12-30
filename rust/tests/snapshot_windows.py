"""Exercise the packaged helper with different PowerShell and process locations."""
import json
import os
import subprocess
from pathlib import Path

from compatibility import link_directory


def exercise_snapshot(root: Path, script: Path):
    work = root.resolve() / "snapshot test"
    private = work / "private"
    process = work / "process"
    go = private / "Go"
    servers = go / "factorio-server"
    version = servers / "versions/2.1.28"
    version.mkdir(parents=True)
    (version / "fixture").touch()
    process.mkdir()
    db = go / "sqlite.db"
    db.write_bytes(b"disposable database fixture")
    (servers / "servers.json").write_text(json.dumps({
        "servers": [{"id": "1", "version": "2.1.28", "paths": {"root": str(servers / "instances/1")}}]
    }))
    link_directory(private / "linked", process)
    command = r"""
        $ErrorActionPreference = 'Stop'
        Set-Location -LiteralPath $env:PRIVATE_ROOT
        [Environment]::CurrentDirectory = $env:PROCESS_ROOT
        & $env:SNAPSHOT_SCRIPT -GoRoot .\Go -Destination $env:SNAPSHOT_DEST -RehearsalDatabase .\Go\sqlite.db
    """

    def run(destination, success):
        env = dict(os.environ, PRIVATE_ROOT=str(private), PROCESS_ROOT=str(process),
                   SNAPSHOT_SCRIPT=str(script.resolve()), SNAPSHOT_DEST=destination)
        result = subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive",
                                 "-ExecutionPolicy", "RemoteSigned", "-Command", command],
                                cwd=process, env=env, capture_output=True, timeout=30)
        assert (result.returncode == 0) == success, (destination, result.stderr)
        assert not list(process.iterdir()), "Unexpected output outside the private directory"

    run(r".\source", True)
    assert (private / "source/sqlite.db").read_bytes() == db.read_bytes()
    assert (private / "source/factorio-server/servers.json").is_file()
    run(r".\source", False)
    run(r".\Go\source", False)
    run(r".\linked\source", False)
    run("Env:SnapshotDestination", False)
    assert not (go / "source").exists()
