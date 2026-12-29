# Factorio Server ReFactored · Rust migration plan

**Proposal for review · No runtime changes**

Build the new manager alongside the existing Go and React app. Ship the first usable preview as a read-only Rust dashboard on a separate port. Prove that the new manager can import a copy of the installation and run two isolated games safely before it controls a real world. Keep the old release available through the rollback rehearsal.

**Target** — One native Rust manager per host, serving a Rust web interface over the VPN. Windows x64 first, with Linux and Docker required for full replacement. Factorio remains the official game executable. A small optional Lua mod supplies in-game data. The browser still uses HTML, CSS and generated WebAssembly loader code. No Go service, React runtime, Node server or desktop application is required in the final installation.

[Review the dashboard](https://www.figma.com/proto/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=11-66&scaling=scale-down-width) · [Track the 133 API entries](rust-route-inventory.csv) · [Inspect the baseline PR](https://github.com/NewWaveOwl/Factorio-Server-GUI-ReFactored/pull/1)

## Scope and baseline

The inventory uses commit `a38afb0` on `feature/vpn-control-room`. It covers [the router table](../src/api/routes.go), including older aliases for the default server. It excludes uncommitted edits. Refresh the comparison at kickoff and before cutover, particularly save selection in bulk start, the Linux launcher, RCON and shutdown handling. Record the deployed build separately. A draft PR is not evidence of what runs on the host.

The approved [Figma screens](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=0-1) define the new dashboard and roles. The existing app also has backup, mod, user and maintenance workflows. Port those even where Figma has no screen yet. Keep the **Server / Flat 10** logo, app name and viewer/admin layouts. Use real status, empty, loading, stale and unavailable states everywhere the prototype uses samples.

## Delivery sequence

Each row is a review milestone. Split large rows into small, independently tested PRs. The evidence column is the condition for moving on. M6 feasibility work can start after M2 on a disposable world.

| Stage | Deliverable | Evidence required |
| --- | --- | --- |
| M0 · Baseline | Pin the actual release and PR revisions. Record sanitized fixtures, current launch options, HTTP responses, socket events, permissions and UI journeys. Build a fake Factorio child for CI. | Two test roots with distinct saves, ports and IDs. Tests reproduce a successful save, a timeout and an interrupted operation without touching a live game. |
| M1 · Import | Cargo workspace, CLI, tracing, configuration reader, SQLite importer, path validation and dry-run report. | Import the same snapshot twice. Counts, IDs, pinned versions, file hashes and login results match. Source contents remain unchanged. Invalid references block activation. |
| M2 · First preview | Axum service and Leptos dashboard. Show instance list, Overview, safe settings, VPN selector, admin sign-in and read-only event stream. | A second VPN device can browse allowed stats. Viewer write attempts fail through HTTP and WebSocket. Switching the monitored VPN changes only that browser. Revocation closes existing streams. |
| M3 · Game processes | Admin instance creation, edit, wipe/delete, start, save, stop, restart, force kill, bulk actions, memory caps, autostart, watchdog, RCON, console and logs. | Run two copied games. Stop one without interrupting the other. Prove save completion, timeout behavior, crash recovery, memory limits and partial bulk failures. |
| M4 · Worlds and backups | Game/server settings, seed and resource controls, preview, map creation, save selection, upload/download, deletion, scheduled backups and cross-instance restore. | Start the restored ZIP in a separate instance. Compare preview and creation inputs. Failed writes preserve the previous save, settings and schedule. |
| M5 · Versions and mods | Pinned versions and channels, download cache, installs, portal login, library, dependencies, presets, packs, sharing, manifests, mod settings and sync from saves. | Reproduce an installed modded world from its manifest. Test missing dependencies, canceled downloads, interrupted Apply, and a shared version still used by another game. |
| M6 · Live statistics | Optional Lua exporter, history, map, players, research, production, consumption, resources and local icon resolution. | Compare against in-game values at matching ticks, force, surface and time window. Test mod absent, unsupported versions, paused games, world reloads and overhead on a large save. |
| M7 · Release candidate | User management, remaining admin UI, help, localization, diagnostics, Windows launcher, Linux startup, Docker images and upgrade instructions. | Clean install and upgrade on Windows and Linux/Docker. Complete every inventory row or approve its replacement. Pass browser, permission, restore and packaging tests. |
| M8 · Cutover | Rehearse rollback, then migrate one real instance in a planned maintenance window. Expand after the trial passes. | Reconnect players, verify the new save, complete a scheduled backup and restore it. Roll back a copy including progress made after the switch. |

**First implementation PR** — Start with M0 and a narrow slice of M1. Add the workspace, fixture generator, CI and a proposed `refactored inspect --source <snapshot> --dry-run` command. Print counts, conflicts and missing files. Exclude secret values. No listener, process management, migration writes or live credentials in this PR. The first visual review comes at M2.

### How to split the work

M5 accounts for 71 of the 133 table entries, including aliases. Split it into version management, library and portal, manifest and dependency resolution, then packs and save synchronization. M4 has 26 entries. Separate settings and world generation from backup and restore so a map editor change cannot hold up recovery testing. Treat process ownership in M3 and telemetry compatibility in M6 as early experiments even though they have fewer routes.

Estimate the remaining work after M2 using measured delivery time for a complete screen, an imported data set and a tested operation. Before scheduling cutover, also measure the largest world's copy, startup, save and restore times. Route counts describe coverage and cannot predict downtime.

## Architecture

| Component | Proposed implementation | Responsibility |
| --- | --- | --- |
| `domain` | Rust types and Serde | IDs, permissions, lifecycle rules, validation, sanitized viewer responses and versioned event formats. No database rows or secrets in browser types. |
| `manager` | Tokio, Axum, tracing | HTTP, WebSocket, login, policy checks, operations, audit trail and embedded web assets. One origin for UI and API. |
| `storage` | SQLite via SQLx, versioned migrations | Import, users, mod relationships, operations and bounded telemetry history. Keep Factorio files in their native formats. |
| `runtime` | Tokio processes and platform adapters | Instance ownership, RCON, OS limits, network interfaces, filesystem operations and backup scheduler. |
| `web` | Leptos compiled to WASM, CSS, SVG/Canvas | One responsive dashboard with viewer and admin states, keyboard navigation, charts, map and localization. |
| `telemetry` | Rust reader plus optional versioned Lua mod | Collect game observations, check freshness, aggregate and publish safe data. Keep game scripts independent of manager credentials. |

Use a single deployable manager with internal modules. Share data types between the API and browser, keeping platform dependencies native-only. Build browser assets separately in CI and embed them in the release. Pin Rust and dependencies. Compare cold load, memory and interaction latency on the actual VPN before committing to the UI bundle size.

**One owner per instance.** Give each server its own serialized operation queue, process handle, generation ID and bounded event stream. Reject conflicting operations as busy. Coordinate shared installs and catalog writes across instances. Persist operation IDs so retries cannot start a second game. After a manager crash, validate process identity, ports and ownership before resuming. If uncertain, block startup and report the conflict. Never target the default game for an unknown ID.

**Process lifecycle.** Track stopped, starting, running, saving, stopping, failed and unknown. A restart waits for a confirmed stop and process exit. Bind RCON to loopback. On Windows, require a fresh engine save completion from the same game generation before quitting. Reject stale output and chat lookalikes. On timeout or disconnect leave the game running and report the failure. Never escalate automatically to kill. Test Linux shutdown separately. Preserve the per-instance Windows [Job Object](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) limit for the game and generator, including zero for inherit, and check the effective cap. Report unsupported platforms explicitly. A cap is not reserved RAM.

**One or all.** Capture the selected save for each stopped instance before bulk start. Validate each selection against that instance. Leave running games alone. Bulk stop reports saved, stopped, skipped and failed games individually. Do not let one timeout block all unrelated games.

### Mod compatibility is a core architectural requirement

Factorio Server ReFactored must adapt to each server's actual game content. Build discovery into M1 and M2 so that the M4 map editor and M6 statistics screens work with modded data from the start. M5 owns installation and refresh of that data.

1. **Discover the active configuration.** Use the server's pinned Factorio executable in an isolated working directory with the same enabled mods, versions, DLC and startup settings. Use [Factorio's prototype dump](https://wiki.factorio.com/Command_line_parameters) where supported. Respect the [settings, prototype and runtime stages](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html). Use a version-compatible runtime adapter for save-specific surfaces and scripted behavior. Never execute mod Lua in the manager process.
2. **Build one catalog per configuration.** Key entries by prototype type and internal name. Keep localized names, icons, dependencies, constraints and supported operations. Invalidate cached data when the binary, mod files, enabled set or startup settings change. Keep runtime observations scoped to the instance and save. If discovery fails, mark stale data and block affected writes until revalidated.
3. **Generate the editor from the catalog.** Show planet and surface choices with their applicable [map generation settings](https://lua-api.factorio.com/latest/prototypes/PlanetPrototype.html). Expose frequency, size and richness only where the [autoplace control](https://lua-api.factorio.com/latest/prototypes/AutoplaceControl.html) supports them. Use the same catalog for browser controls and backend validation. Preview and create with the same seed, mod set and settings. Invalidate the preview if inputs change. Never assume a planet supports a custom starting location or that a setting changes already generated terrain.
4. **Respect setting scope.** Render typed inputs with the declared defaults, allowed values and ranges. Distinguish [startup, runtime-global and per-player settings](https://lua-api.factorio.com/latest/classes/LuaSettings.html). Indicate when a restart is required. Preserve unknown fields and opaque mod data during edits, imports and restores.
5. **Carry content into the dashboard.** Resolve added technologies, science packs, items, fluids, resource statistics and icons by their actual IDs. For custom scripts without a supported interface, show what is unavailable and allow a dedicated adapter. Keep unaffected features usable.

**Release test** — Run a vanilla instance and a modded instance side by side. Include a new resource, a planet or surface, a control without richness, a startup setting that changes content, a modded technology and a scripted feature without an adapter. Verify discovery, preview, creation, load, statistics and a settings round trip. Change the mod set and repeat. Fail the test on cross-server leakage, lost values, obsolete controls or silent replacement with vanilla defaults.

## Access and VPN behavior

See the [screen index and admin request walkthrough](app-design.md) for the viewer and administrator flows.

[PR #1 currently allows some guest actions](../src/api/play.go). Replace that permission at the service boundary. The VPN determines which clients can reach a shared dashboard. An authenticated manager role determines who may change the game. Factorio's in-game admin list stays separate.

| Action | Allowed VPN viewer | Signed-in manager admin |
| --- | --- | --- |
| View all game statistics, player map and non-sensitive settings for shared servers | Yes | Yes |
| Switch monitored VPN, server, surface, player or chart interval | Local preference | Local preference |
| Request admin access and check the decision | Own request only | Review requests for the selected server |
| Change server VPN or sharing rules | No | Only from a trusted management address or localhost |
| Start, stop, restart, save, create a map, change memory or edit settings | No | Yes |
| Read raw logs, manage users, access console, download saves, manage mods and backups | No | Yes |

- Import `private` as private and `admins` as login-only. Convert `everyone` to viewer-only sharing on the existing validated network. Never widen a network. Missing, malformed or ambiguous adapter rules keep sharing off until reviewed.
- Show Radmin VPN, Tailscale, ZeroTier and WireGuard when available. Detect actual adapters, allow custom names, and clearly distinguish installed, interface up, reachable and unknown. Do not infer group membership from an IP. The selector in the header only changes the local display.
- An admin can select the sharing interface and peer range in Settings. Show affected clients and keep local recovery available. Validate both the direct peer and local destination against the selected active adapter, then revoke obsolete sessions. Treat the game bind address as a separate setting with a restart preview.
- Joining or disconnecting a provider is a separate optional integration. Verify each provider's supported control interface and permissions in a lab before offering it. Keep monitoring functional without elevated privileges. Never silently reroute the host or disconnect the active administrator.
- Require password login for management, expire sessions server-side, validate request origin and protect writes against CSRF. Check permissions on each command and subscription, including after a role or policy change. Follow [OWASP WebSocket guidance](https://cheatsheetseries.owasp.org/cheatsheets/WebSocket_Security_Cheat_Sheet.html). Restrict management traffic to a protected connection.
- Publish explicit viewer data types. Omit secrets, raw command output, filesystem paths, credentials, provider keys and unrelated host interfaces. Add tests using distinctive dummy secrets and check responses, error messages, events and logs.

### Sign-in policy per server

- Default **Require viewer password** to **Off** for shared servers. Allow read-only access on the approved network. When enabled, check the separate viewer password before serving data or opening subscriptions. Revoke existing viewer sessions on enablement or rotation. Preserve imported access restrictions.
- Store one two-factor authentication (2FA) switch per server. Default to **Off** for new servers and imports without a policy. Only admins may change it. Show the effective setting in Users without individual overrides.
- When on, require a verified second factor for every manager account accessing that server. Guide unenrolled users through setup before granting access. Recheck the target server's policy on session reuse, server switches and WebSocket connections. Keep manager sign-in separate from Factorio game access.
- When off, omit the second-factor challenge. Keep password checks and role restrictions in effect. Require admin verification for policy changes and record them in the audit log.
- Require at least **8 characters** for new, changed and temporary account passwords. Apply the same minimum to viewer and game passwords when set. Validate in the UI and backend. Preserve existing credentials on import.
- Test both policy states, including an account that switches between two differently configured servers. Verify a 7-character password fails and an 8-character password passes the length check. Cover password resets and direct API requests.

### Admin requests

The [request walkthrough](app-design.md#walk-through-an-admin-request) uses local accounts and a private handoff. No email service is required. Allow local first-owner setup exactly once on an uninitialized installation. Preserve existing owners during import and never expose bootstrap to remote viewers.

| State | Required server behavior |
| --- | --- |
| Pending | Accept a unique username and confirmed password of at least eight characters. Reserve the username and store only a [password hash](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html). Bind the pending account to the request ID and server ID. Never replace a password or promote an existing account by name. |
| Code issued | Generate an unpredictable six-digit code with a secure random source. Deliver it privately to the requester. Store a keyed verifier, keep the key separate from the database and exclude codes and passwords from admin responses, URLs and logs. Use a separate session-bound status lookup. |
| Waiting for review | Require an authorized admin on the same server to enter the code received over a trusted private channel. Enforce a 15-minute lifetime and a proposed three failed attempts per request across all reviewers. Limit submissions and retries separately. Use the server clock. |
| Verified | Consume the code atomically. Require the reviewer to confirm the sender’s identity and reauthenticate before approval. A code match alone grants no rights. Bind the decision to the verified request, reviewer and server. |
| Approved | Activate only the pending account for this server in a single transaction. Require a fresh password sign-in and any server-required 2FA enrollment before granting management access. Keep the original viewer session read-only. |
| Declined, locked or expired | Grant no rights. Invalidate the code and retire pending credentials. Permit a new request subject to rate limits. Never reopen a terminal request. |

Follow the [OWASP guidance on single-use codes](https://cheatsheetseries.owasp.org/cheatsheets/Multifactor_Authentication_Cheat_Sheet.html) and [per-request authorization](https://cheatsheetseries.owasp.org/cheatsheets/Authorization_Cheat_Sheet.html). Record request, reviewer, account, server, timestamp and outcome without secrets. Reject self-approval, duplicate submissions, banned accounts, revoked reviewers and cross-server actions.

**Acceptance tests.** Exercise both 2FA states, password length boundaries, leading zeroes, code replay, expiry at 15 minutes and a third failed attempt after reconnecting. Race two verifications and opposing decisions. Confirm only one outcome commits, an existing username cannot be claimed, and a pending viewer cannot reach admin APIs or subscriptions.

## Migration contracts

The [CSV](rust-route-inventory.csv) has one row per Go `apiRoutes` entry. `Go ServerOff` records the existing middleware flag. Recheck running-state requirements in each Rust operation. The target columns describe proposed behavior. `Viewer summary` means a filtered response. `App metadata` is limited to the admitted dashboard. `Own session` only affects the caller.

Use versioned routes under `/api/v1` and explicit server IDs for every game operation. Consolidate old aliases after identifying consumers. For example, replace the two save-removal GETs with `DELETE /api/v1/servers/{id}/saves/{name}`. Retire all eight mutating GETs with clear migration instructions and no redirect that performs a write. Record replacement path, test and PR link for each row as work lands. Do not expose legacy routes to regain guest write access.

| Contracts outside that table | Destination and test |
| --- | --- |
| [Router](../src/api/routes.go) login, info, duplicate public locale reads, static assets and deep links | M2 and M7. Test refresh, sign-in, logout, browser back and old bookmarks including `/play` and `/servers`. |
| [VPN wrapper](../src/api/vpn.go) under `/api/play` | M2 session, login, logout, servers and access. M3/M4 split action into typed admin operations for power, bulk power, memory, settings, preview and create. |
| [WebSocket](../src/api/websocket/wsclient.go) at `/ws` | M2 status, M3 game logs and commands, M5 mod progress, M6 telemetry. Scope every subscription by server. Check reconnect, resync, slow clients and revocation. |
| `/share/{modpack}` | M5. Inventory existing links. Preserve intentional sharing with explicit enablement and revocation. Review link changes before retiring old URLs. |
| CLI, environment, startup scripts and scheduled tasks | M1 and M7. Document every renamed option and test previous launch paths, working directories, service restarts, custom glibc and volume mounts. |

## Data transfer

1. **Inventory.** Resolve configured locations from [bootstrap](../src/bootstrap/config.go) and [the server catalog](../src/factorio/manager.go). Include config, data directory, server root, external storage and backup targets. Record required free space and any links that escape those roots. Create a consistent [SQLite backup](https://www.sqlite.org/backup.html) and copy stable files. Repeat with all writers stopped at cutover.
2. **Stage.** Write to a separate root and database. Rebase absolute paths and mod artifact references. Reject unresolved links back to the live root, duplicate IDs or ports and missing dependencies. Use different web, game and RCON ports, disable public advertising, autostart, watchdog restarts, automatic backups and external downloads during rehearsal. Use test credentials.
3. **Import.** Run versioned, repeatable migrations in transactions. Stage file writes and publish only after validation. Preserve the source and a resumable journal. For an older single-server or LevelDB deployment, rehearse the legacy conversion on a disposable copy first.
4. **Compare.** Check counts, keys, file hashes, missing dependencies, soft-deleted rows, admin login and save loadability. Fail on unexplained differences. Keep reports sanitized and backups access-controlled. Rehearse interruption and a second import.

| Source | Preserve or translate |
| --- | --- |
| `conf.json`, environment and `vpn-access.json` | Listener and trusted host rules, paths, logging, network selection and the stricter role mapping above. |
| `servers.json`, `versions/`, `downloads/`, `instances/` | IDs and next ID, versions, channels, ports, binds, memory, selected save, pending restart, autostart intent and per-game paths. Retain catalog compatibility initially. |
| [Users](../src/api/auth.go) and [mod tables](../src/factorio/mod_library_models.go) in SQLite | Preserve user IDs, roles, base64-wrapped bcrypt hashes, assets, presets, manifests, item flags and settings blobs. Test a fixture login. Expire old cookies and require fresh sign-in. |
| Instance files and shared library | ZIPs, INI, settings JSON, in-game admin lists, mods, packs, mod settings, logs and localizations. Preserve unknown settings and exact installed versions. |
| Data directory backups | Cross-instance restores, schedules, pinning, retention and names. Keep deletion disabled until a restore test succeeds. |
| Portal and RCON credentials | Import only from protected local storage at activation or require re-entry. Never commit credentials, snapshots, real player data or game binaries. |

## Live game data

Use the existing manager's status and logs for process health. For deeper statistics, test a small optional exporter on a **copy** with the exact Factorio and mod versions. Confirm multiplayer compatibility, player installation requirements, achievement implications and save portability before enabling it on any real world. Never inject console scripts or install a mod automatically.

- **Map and players.** Use [LuaPlayer](https://lua-api.factorio.com/latest/classes/LuaPlayer.html) physical position and surface for markers. Prototype a bounded cache of charted terrain per force and surface. Verify marker alignment after travel and respawn. If only coordinates are available, show coordinates and hide the terrain layer.
- **Research.** Read [LuaForce](https://lua-api.factorio.com/latest/classes/LuaForce.html) current technology, progress and queue. Handle no active research, repeatable technologies and modded science packs. Match the [Research screen](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=12-507).
- **Production and resources.** Start with per-surface item and fluid [flow statistics](https://lua-api.factorio.com/latest/classes/LuaFlowStatistics.html). Compare production and consumption with the same time range in Factorio. The [Resources view](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=28-1102) must distinguish production rates from stock or remaining ore. Leave unmeasured quantities unavailable.
- **Transport.** Test server-only [script output](https://lua-api.factorio.com/latest/classes/LuaHelpers.html#write_file) with a schema version, world identity, sequence and tick. Read bounded complete snapshots. Reject incomplete, stale or oversized data. Reset history boundaries on a new save or tick rollback. Limit retention and aggregate older points. Start with a two-second player refresh and ten-second statistics refresh, then tune against measured game update time.
- **Icons.** Resolve technology, item and fluid icons from the operator's installed game and enabled mods. Cache only approved icon IDs and provide neutral fallbacks for missing assets. Keep proprietary game graphics out of Git, installers and container images. Review permissions before making assets available beyond the private deployment.

## Verification and release

Run formatting, Clippy, workspace tests, the WASM build and browser tests in CI. Run native process tests on Windows and Linux and a container smoke test with persistent volumes. Keep real binaries and modded saves in an isolated private test environment. Build release artifacts on the fork with publishing disabled for test branches.

| Failure to rehearse | Required result |
| --- | --- |
| Viewer submits admin actions, changes VPN preference or keeps a socket after revocation | No mutation. Revoked stream closes. No sensitive fields in responses. |
| Two simultaneous starts, manager crash, reused PID, invalid target or unavailable RCON | At most one game per instance. No command reaches another game. The operator can see unresolved state. |
| Chat mimics save completion, disk fills, engine hangs or process exits mid-save | No false success, unattended kill or lost last good save. A restart cannot race shutdown. |
| Invalid ZIP path, interrupted mod update, missing version or failed restore | No writes outside the stage. Existing playable data remains usable. |
| Exporter stops, player changes surface, save rewinds or client reconnects | Clear stale or missing status, correct surface and no mixing of histories. |
| Backup or VPN policy is imported twice | No duplicate jobs, widened sharing or resurrected users. |

### Rehearsal, switch and rollback

1. Record the installed Go release, active games and latest save per game. Test the old release against a restored copy. Measure copy time, restart time, disk headroom, baseline memory, CPU and game update time. Use the rehearsal to set downtime and performance limits.
2. Run the Rust candidate for a proposed 24-hour trial on isolated copies, including a backup cycle, two simultaneous games, a second VPN client, a modded save and a manager restart. Compare against baseline. Resolve unexplained regressions before switching.
3. Schedule a maintenance window after review. Pause new writes and scheduled work. Save and stop the selected game with confirmation. Disable its Go autostart and watchdog ownership. If the old manager cannot isolate it, stop the old manager and its games cleanly for a whole-host switch. Never share writable databases, roots or schedulers between managers.
4. Take the final snapshot and verify it. Import to the candidate root, apply production bindings and start one game with sharing restricted. Keep the same Factorio version and mod set. Check admin login, player join, viewer permissions, logs, save, restore on a copy and restart. Re-enable sharing, schedules and autostart deliberately. Expand one game at a time.
5. **Rollback triggers** include failed login or join, inconsistent data, an unauthorized write, missing save confirmation, repeated crashes or unacceptable performance. Disable Rust writes and autostart, preserve diagnostic data, save if safe and release its ports. Archive all new saves and configuration changes separately.
6. Restore the known-good Go installation and data into its original isolated layout. Validate the newest post-switch save with matching mods and binary on a copy before carrying it back. If incompatible, retain both versions and get explicit approval before discarding progress. Restore private access first so the old guest-edit behavior cannot return. Verify join, save, backup and administration again.

**Completion criteria** — All inventory items have linked tests and a reviewed disposition. Approved dashboard flows work against real data or clearly report unavailable features. The release installs without Go or Node on the host. A rollback preserving new progress has been demonstrated. Only then retire the old build pipeline and archive its source under a release tag. Keep each PR unmerged until its tests and review are complete.
