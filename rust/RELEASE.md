# M7 · Release candidate

For an explicitly activated Windows deployment, follow [the M8 cutover runbook](CUTOVER.md). The M7 launchers below are for isolated rehearsals on copies. Keep the current manager and game data untouched. The archive includes one x64 executable with both browser applications, a launcher and an optional exporter ZIP. It contains no game, portal token, user account or world. Do not enable real-world writes or autostart during review.

## Install from a checked archive

Compare SHA-256 with the checksum from the same trusted build using `Get-FileHash` or `sha256sum -c`. The internal manifest lists every payload file and its SHA-256. Keep separate directories for releases and private state. Extract as the intended service user. Check `refactored --version` against the revision in the manifest. No Go, Node, Rust, Python or external UI files are required to serve the dashboard.

### Windows x64

Run these PowerShell commands from the extracted directory under a private account. Ensure that only that account can access the state directory. The first command prints a one-time setup key. Store it privately and use it in the browser to create the first owner.

```powershell
$env:REFACTORED_STATE = Join-Path $env:LOCALAPPDATA 'FactorioServerRefactored'
.\refactored.exe dashboard init $env:REFACTORED_STATE
.\start.cmd
```

Use the printed loopback URL. For later starts run only the launcher. To use Task Scheduler point the action at the absolute executable path with arguments `dashboard serve "ABSOLUTE_STATE_DIRECTORY" 8707`. Use the same account and prevent overlapping starts.

### Linux x64

The CI binary targets Ubuntu 24.04 with glibc. Use an unprivileged account.

```sh
umask 077
export REFACTORED_STATE="$HOME/.factorio-server-refactored"
./refactored dashboard init "$REFACTORED_STATE"
./start.sh
```

Both launchers resolve the executable relative to themselves and default to port 8707. Use an absolute REFACTORED_STATE and set REFACTORED_PORT to change the listener. Port 0 chooses a free port. Pass feed, exporter or VPN options after the launcher as described in DASHBOARD.md. The Linux launcher accepts an explicit REFACTORED_LOADER and its matching REFACTORED_LIBRARY_PATH for a custom glibc. These settings apply to the manager only.

The optional systemd unit uses /opt/refactored and a private /var/lib/refactored. Install the files as root-owned read-only assets. Create the dedicated refactored service user and a private /var/lib/refactored directory owned by that user. As that user run /opt/refactored/refactored dashboard init /var/lib/refactored/state before starting the unit. Keep the setup key out of the journal. Review the service environment and paths before enabling startup.

### Docker on Linux

Build from the extracted Linux folder. Keep the named volume private. The image runs as UID 10001. Use native Linux host networking to preserve loopback access and peer checks. Publishing a bridge port cannot reach the private listener. Never proxy it as an authenticated remote endpoint.

```sh
docker build -t refactored:review .
docker volume create refactored-review
docker run --rm --log-driver none -v refactored-review:/data refactored:review dashboard init /data/state
docker run --rm --read-only --network host -v refactored-review:/data refactored:review
```

Recreate the container using the last command. On an upgrade stop the old container and use the new image with the same volume and arguments `dashboard upgrade /data/state /data/next`. Then serve /data/next. Never delete the volume to fix a startup error.

## Upgrade and restore

Keep each `INSTANCE.icons.json` file with its private dashboard backup. Upgrade and restore copy the caches for registered instances into the new state. Both commands and `dashboard check` accept missing caches. A linked, oversized or unreadable cache, or one that cannot be parsed, blocks publication. If a cache is damaged, keep the original backup intact and retry on a separate copy with the affected optional file removed. The viewer shows neutral placeholders for missing icons. See [private icon setup](TELEMETRY.md#private-icons) to rebuild them from the matching game and mods.

Stop the dashboard first. Use a private existing parent directory. Keep a separate private backup of the stopped state directory including manager.key, manager.sqlite and any SQLite sidecars. Never distribute the key or include it with support requests.

```text
refactored dashboard check OLD
refactored dashboard upgrade OLD NEW
refactored dashboard check NEW
refactored dashboard serve NEW 8707
```

Check owner login, viewer restrictions, server order, status, language choices, audit and telemetry before changing the startup path. Check, upgrade and restore hold the dashboard lock while copying the database, its WAL or rollback journal, and the key to a private temporary directory. SQLite only opens the copy. Allow space for that temporary copy in addition to the new state. Keep the operating system's temporary directory private. Upgrades and restores accept dashboard schema 1 and require a new directory outside the source. State backups contain credentials. Restrict read access to the service account. The current game feed, TLS credentials, exporter bindings, world labs and workshop directories remain separate. Maintain separate backups for those. Verification checks account names, roles, schema 1 password formats, viewer credentials and authenticator enrollments. A configured instance needs a non-banned owner or administrator with a permanent password. A fresh instance may instead have its original setup digest and no accounts. A well-formed hash cannot prove that the expected password still works. Test logins and enrolled accounts before switching.

For rollback stop NEW, preserve it, then start the earlier binary on OLD. To rehearse restoration from a trusted offline backup use `dashboard restore BACKUP FRESH` and serve FRESH. Reconcile account changes made since the backup before reopening sharing. Check for a stale service or a missing volume if startup fails. Never initialize over an existing account directory.

## Administrator tools

Maintenance shows build identity, platform, live feed state and recent action results for the selected instance. Language upload requires an admin or owner session and password confirmation. Use a lowercase language filename such as fr.json. Up to twelve 64 KiB dictionaries per instance are accepted. The refactored section translates the signed-in toolbar. English is the fallback. The remaining Go keys round-trip for editors. The live dashboard includes English, Russian and Simplified Chinese. See [Dashboard languages](DASHBOARD.md#dashboard-languages) for fallback behavior and game content. Help describes stale readings and recovery. Users & access manages permissions.

The runtime command exposes the local rehearsal console from README.md. Use `refactored runtime --trust-game --control - INSTALL NEW_ROOT MIB MODS` with trusted disposable copies. See WORLDS.md and WORKSHOP.md for local administrator commands. The dashboard cannot forward arbitrary game or filesystem commands. Old Go startup options, shared links and sessions are not silently imported. Use the offline inspect, import, discovery and dashboard import sequence in DASHBOARD.md. The old --dir option remains an input to snapshot preparation. Configure trusted game installations per lab. Keep the original Go launcher, environment and scheduled tasks disabled in this isolated rehearsal. Do not pass Go flags to the Rust executable.

### Go launcher migration

Leave the original install.sh, setup.sh, scheduled tasks and configuration with the old release. Start the candidate separately. The launcher ignores all FSM_* variables. Use these mappings when reviewing a host.

| Old option and variable | Candidate behavior |
|---|---|
| --conf / FSM_CONF, --servers-root / FSM_SERVERS_ROOT, --fsm-data-dir / FSM_DATA_DIR | Rebase conf.json and the catalog in a snapshot. Select it explicitly with --source. Use REFACTORED_STATE for the new dashboard directory. |
| --dir / FSM_DIR, --bin / FSM_BINARY, --config / FSM_FACTORIO_CONFIG_FILE | Preserve the rebased installation paths in the snapshot. The runtime takes a trusted INSTALL and generates a separate INI. |
| --port / FSM_PORT, --host / FSM_SERVER_IP | Set REFACTORED_PORT or pass the port to dashboard serve. The local listener stays on loopback. VPN access requires explicit --https and per-instance policy. |
| --game-bind-address / FSM_FACTORIO_IP, --game-port-range / FSM_GAME_PORT_RANGE, --rcon-port / FSM_RCON_PORT | Isolated runtime games use temporary loopback ports. No public game binding is inherited. |
| --glibc-custom / FSM_GLIBC_CUSTOM, --glibc-loc / FSM_GLIBC_LOCATION, --glibc-lib-loc / FSM_GLIBC_LIB | For the Linux manager only use REFACTORED_LOADER with REFACTORED_LIBRARY_PATH. Custom Factorio loaders remain unqualified. |
| --autostart / FSM_AUTOSTART | Service startup is separate from game startup. Use the local runtime --control policy only for disposable games. |
| --max-upload / FSM_MAX_UPLOAD | Each command has its own limits. There is no global override. |
| --mod-pack-dir / FSM_MODPACK_DIR, --locales-dir / FSM_LOCALES_DIR | Use the workshop library in a separate lab. Import reviewed JSON languages in Maintenance for each server. |

## Build and review

From rust/ use the repository toolchain, wasm32-unknown-unknown target, wasm-bindgen 0.2.131 and Python 3.13. Run `python release/build.py` then `python tests/release.py`. Set TEST_DOCKER=1 on an isolated Linux Docker host for the volume rehearsal. CI stores short-lived test archives only. No GitHub release, registry push or deployment occurs.
