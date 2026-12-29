# Factorio Server Manager (fork)

This fork binds Factorio RCON to IPv4 loopback using `--rcon-bind` and requires a game version supporting that flag.
Set `FSM_ADMIN_IP` to a single trusted client IP before starting the manager to restrict the full dashboard, manager API and WebSocket to that client and localhost.
The check uses the direct TCP peer. Without `FSM_ADMIN_IP`, private mode disables VPN sharing but anyone who can reach the dashboard can still sign in with valid credentials. A local reverse proxy must enforce its own client restrictions.

### VPN and game controls

Open **VPN & game controls** in the manager, or visit `/play`. The page uses the existing admin account. The default mode keeps VPN sharing off. Set `FSM_LISTEN_IP=127.0.0.1` to run a local test with no remote dashboard listener. The listen address is independent of the game bind address.

To share the game page, set `FSM_ADMIN_IP` and sign in from that address or localhost. Under **VPN access**, choose the VPN network adapter and allowed IPv4 range. Choose **Admin password required** or **Everyone can play and edit**. The latter allows matching peers to create maps, edit gameplay settings and start or stop individual games without signing in. Only signed-in administrators can start or stop all games and set memory caps. Only the trusted administrator can change sharing. Switching back to private revokes VPN access on the next request. The policy is saved in `vpn-access.json` under the configured data directory.

The dashboard uses HTTP. Use a private, encrypted network and scope the host firewall to the intended VPN peers. The manager checks the actual peer and the local destination address. It cannot verify a named Radmin group, so use a narrow prefix such as a single peer's `/32` if the host joins multiple groups. Anyone in scope can consume disk space by creating maps in everyone mode. The status light indicates an active adapter with an IPv4 address. Use the [Radmin client](https://www.radmin-vpn.com/help/index.html) to join or leave a network. A different VPN adapter, such as [Tailscale](https://tailscale.com/docs/reference/tailscale-cli), can be selected without switching providers in the manager.

Stop the selected game before changing settings or generating maps. Preview and creation use its installed mods and the same seed. The generator needs a filesystem that supports hard links, such as NTFS. Existing saves are preserved. Creating a save changes what **Load latest** will select.

**Load latest** asks Factorio to load the newest save at startup. **Start all** uses the highlighted choice for each stopped server, including choices made before switching between servers. Map preview and creation use the same custom glibc settings as server startup.

On 64-bit Windows, a memory cap limits committed memory for each game or generator process through a [Windows job object](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects). Zero inherits the host limit. A parent job can impose a lower cap. A low value can cause a game to terminate.

Windows **Save & stop** needs RCON and matching log entries for loading the world, starting its manual save and finishing it. A competing manager save returns a busy error. Use lowercase `/save` or `/server-save` in the console. A rejected command, save error or timeout cancels shutdown.

After a timeout, each manager save for that game process uses a unique `.fsm-save-*` folder inside the saves directory. The manager waits for both the matching RCON acknowledgment and the save log for that path, in either order. It checks the ZIP for a Factorio level and moves it to the requested filename before quitting. If recovery fails, check the game log and the recovery folder for an unconfirmed copy.

For an isolated acceptance test, build both the Go executable and the web assets with `npm ci` and `npm run build`. Copy the built `app` directory beside the executable. Use a fresh configuration, data directory, server root, game ports and copies of saves. Verify that stopping one game leaves a second game running. Test both sharing modes with a second VPN device and verify that it cannot open the full manager.

Web UI for running several Factorio servers on one machine: Linux (Docker) or Windows (native exe, or Docker Desktop).

Fork of [OpenFactorioServerManager/factorio-server-manager](https://github.com/OpenFactorioServerManager/factorio-server-manager), reworked into a multi-server manager with a mod library, backups and a Windows build. History: [CHANGELOG.md](CHANGELOG.md) and [ROADMAP.md](ROADMAP.md). The original changelog is kept in [CHANGELOG-upstream.md](CHANGELOG-upstream.md).

![Servers](screenshots/01-servers.png)

## Features
* Multiple servers, each with its own saves, mods, config and logs
* Mod library with a per-server manifest, Apply preview and Sync from a save (Match save / Add from save)
* Scheduled save backups: retention, pin, rename, restore into any server
* Factorio versions are pinned per server; stab/exp channels change only when you ask
* Watchdog, RCON status, logs, inline server settings
* Help tab with a quick start and a danger zone (wipe or delete a server)
* Languages: EN, RU

![Mod library](screenshots/02-mod-library.png)
![Backups](screenshots/03-backups.png)

| Help tab: quick start and how-to | Russian interface |
|---|---|
| ![Help](screenshots/04-help.png) | ![Russian UI](screenshots/06-ru.png) |

## Quick start: Linux (Docker)

```bash
docker run -it --rm --network host \
  -v /opt/fsm-data:/opt/fsm-data \
  ghcr.io/joey00797-cell/fsm:latest
```

`--network host` lets the wizard detect your IP and gateway. It asks about macvlan first (own LAN IP for the container, host IP + 1), then ports, and writes a start script:

```bash
bash /opt/fsm-data/fsm-start.sh
```

The URL and the initial admin password are printed on start. Change the password after the first login.

![Linux banner](screenshots/05-linux-banner.png)

## Quick start: Linux without Docker

One line installs the latest release (and updates it later: run it again and it offers the update):

```bash
curl -fsSL https://raw.githubusercontent.com/joey00797-cell/factorio-server-manager/master/install.sh | bash
cd /opt/fsm && ./start.sh
```

To read the script first: `curl -fsSL <url> -o install.sh && less install.sh && bash install.sh`.

The installer needs `curl` and `unzip` (or `python3`). It installs into `/opt/fsm` for root and `~/fsm` otherwise (change with `FSM_DIR=/path`). `start.sh` checks `xz`, `tar` and CA certificates, asks for the web port and display IP on the first launch, and keeps everything (database, backups, servers) next to the script. Updates replace only the binary, `app/` and `start.sh`.

## Quick start: Windows without Docker

1. Download `fsm-windows-*.zip` from [Releases](https://github.com/joey00797-cell/factorio-server-manager/releases) and extract it to a folder you own.
2. Run `start.bat`. On the first launch it prepares Factorio and asks for the web port and display IP.
3. Open the printed URL, log in as `admin` with the printed password, create a server, upload a save.

Preparing Factorio needs the game: the Steam client, a client zip next to `start.bat`, or a folder path you type in. The script takes only `factorio.exe` from it and downloads the matching headless data. Stop all servers before preparing another version. Allow the server UDP port in Windows Firewall.

## Quick start: Windows with Docker Desktop

Run the wizard with your folder mounted (`-v C:\fsm-data:/opt/fsm-data`, without `--network host`), then `docker compose up -d` in that folder. macvlan does not work on Docker Desktop.

## Building from source
See [DEVELOPMENT.md](DEVELOPMENT.md).

## Contributing
1. Fork it, use `develop` as the base branch
2. Create a feature branch, commit, push
3. Add a line to CHANGELOG.md and ROADMAP.md
4. Open a pull request against `develop`

## Credits
* Original project: **Mitch Roote**, [knoxfighter](https://github.com/knoxfighter), [Jannaahs](https://github.com/jannaahs) and [all contributors](https://github.com/OpenFactorioServerManager/factorio-server-manager/graphs/contributors)
* Multi-server work: thanks to @TheCoolestPaul
* **mickael9** for reverse engineering the Factorio save format: https://forums.factorio.com/viewtopic.php?f=5&t=8568

Not affiliated with Factorio or Wube Software.

## License
MIT, see [LICENSE.md](LICENSE.md).
