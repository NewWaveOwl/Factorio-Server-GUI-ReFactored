# M8 · Windows games under Rust supervision

The initial import stages one primary server. Local administrators can then [create independent servers and preview, create and switch maps](WORLDS.md#hosted-dashboard). Before manager maintenance, stop all games and preserve the entire host directory. For recovery check the active selection in each server’s `active-world.json` when present.

Factorio still runs the operator's pinned binary with the same mods. The Rust manager owns the process, loopback RCON, game saves, backup timer and private dashboard. The standard `dashboard serve` command remains read-only for games. Never point both managers at one working directory.

## Prepare the handoff

Use a new directory on a local disk accessible only to the service account and system administrators. Retain the old release, database, original configuration, task definitions, saves, mods and settings. Record hashes, free space, timing, active players, access policy, schedules and a rollback deadline. Budget for several full copies. Keep the exporter off. A trusted binary and mods are required. The manager does not sandbox them.

The Windows helper supports one numeric instance in the default managed layout with local SQLite, version, mod library and backup directories. Run it first with `-RehearsalDatabase` pointing to a separate consistent database copy. It will copy the current files for practice only. Use quiescent input and verify checksums. Do not treat a rehearsal as the final snapshot. Keep credentials, account data, absolute paths and logs out of reports.

Relative snapshot destinations use the current PowerShell filesystem location. Check it with `Get-Location` before running the helper.

For the final snapshot use the old manager's confirmed Save and Stop. Confirm game exit and a readable final ZIP. Disable Go's scheduled task, including reboot triggers. Stop the old manager and verify the processes and port owners are gone. Preserve the Go root in place. The following PowerShell commands use an existing private parent directory and fresh paths. Stop on the first error.

```powershell
.\Snapshot.ps1 -GoRoot $GoRoot -Destination .\source
.\refactored.exe inspect --source .\source --dry-run
.\refactored.exe import --source .\source --destination .\lab
.\refactored.exe dashboard stage .\lab .\host 1 6144 --trust-game
.\refactored.exe dashboard check .\host
```

The example selects Go ID 1 with a 6144 MiB Windows process limit. `stage` imports the dashboard accounts, resolves Load Latest once and verifies a full working copy. Both `Load Latest` and `Load Latest (name.zip)` select by modification time, even if the displayed filename is stale. Compare the reported SHA-256 with the chosen Go save and independently check the game binary, mods, admin list and settings. The new writable save is `host/game/saves/World.zip`. The original names, earlier saves and older backups remain in the snapshot. The dashboard catalog describes that import. Use the live controls for the active game. Keep the host at its original absolute path.

## Start and test

For saved map, research and production reports, add `--save-reports` after the optional activation address and before `--autostart`. Rehearse with the same game, mods and save first. Allow space for a private copy of the mods and save and memory for one extra offline Factorio process during refresh. See [saved reports](TELEMETRY.md#saved-reports).

```powershell
# Rehearsal only. Game uses a random loopback port. Timer in seconds, zero disables it.
.\refactored.exe dashboard host .\host 18476 60 --trust-game

# Fresh production host after the final snapshot. Supply the exact imported IP and port.
.\refactored.exe dashboard host .\host 18476 3600 --trust-game --activate $GameEndpoint
```

Limit the game firewall rule to the selected VPN adapter and subnet. The dashboard defaults to loopback. For direct VPN administration follow the [HTTPS sharing procedure](DASHBOARD.md#vpn-lab). Otherwise forward the same port over SSH and open `http://127.0.0.1:18476`. Verify the imported administrator can sign in and a viewer cannot issue commands. Start the game, verify the UDP bind and game logs, test a player join and check save, backup and restart. Backup makes a confirmed save and publishes a verified ZIP under `host/backups`. Monitor disk space and archive backups separately. No automatic deletion. Configure a single boot task after validation, waiting for the VPN and adding `--autostart` only when approved.

A control response of 202 records admission. Wait for the result and matching state. If Start fails and the game remains in Starting, restore local RCON connectivity and choose **Retry connection**. This sends `retry` to probe the same process. If it has already exited, the host returns HTTP 409. Check the current state and choose **Start** explicitly to launch a replacement. Save & stop also retries readiness before attempting a confirmed save and shutdown.

If recovery fails or a lease survives, inspect the process, logs, current ZIP and outstanding save stages before recovery. Never clear an ownership marker to force a restart. Always use Save & stop and confirm exit before stopping the manager. An unexpected host shutdown requires checking newer autosaves before starting again.

## Roll back without discarding progress

Disable the Rust boot task. Save and stop with confirmation if safe, preserve the entire host and verify ports are released. Keep the newest confirmed world and any potentially newer autosaves separately. Test the newest world **and** a scheduled backup in a separate Go copy with identical game build, mods and settings. Verify the expected game tick, join, save, shutdown and reload. Use an explicit new save name. Do not overwrite the fallback world. Reconcile credentials, role changes, bans and access restrictions before reconnecting clients. Keep management local if Go cannot enforce the new policy. If compatibility is uncertain, retain both timelines and obtain approval before reverting progress. Only then switch the firewall and scheduled ownership back and retest.

The dashboard recovery commands cover accounts and preferences only. They do not restore game data. The Windows helper does not migrate custom absolute paths, sharing, external credentials, multiple servers or background jobs. Workshop and world editing remain separate workflows. Keep the Go release and pipeline available during the trial.
