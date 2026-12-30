# Factorio Server ReFactored · Rust migration plan

**Implementation plan · `rust-development` → `rust-production`**

**Status** — [M0 compatibility](rust-baseline.md) and [M1 offline import and discovery](../rust/README.md#step-4--offline-import-and-discovery) have landed on `rust-production`. [M2](../rust/crates/web/README.md) is in progress with a read-only sample dashboard. The Go manager remains in production. No candidate has permission to run a live server.

[Roadmap](#delivery-sequence) · [Architecture](#architecture) · [MVVM](#mvvm-frontend) · [Mods](#mod-compatibility) · [Access](#access-and-vpn-behavior) · [Data transfer](#data-transfer) · [Performance](#performance-targets) · [Release and rollback](#verification-and-release)

## Decision and scope

Build the new manager alongside the existing Go and React app. Ship the first usable preview on a separate port with read-only game monitoring. Account and sharing changes in the preview affect its isolated database and configuration only. Prove that the new manager can import a copy of the installation and run two isolated games safely before it controls a real world. Keep the old release available through the rollback rehearsal.

**Target** — One native Rust manager per host, serving a Rust web interface over the VPN. Windows x64 first, with Linux and Docker required for full replacement. Factorio remains the official game executable. A small optional Lua mod supplies in-game data. The browser still uses HTML, CSS and generated WebAssembly loader code. No Go service, React runtime, Node server or desktop application is required in the final installation.

[Review the dashboard](https://www.figma.com/proto/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=11-66&scaling=scale-down-width) · [Track the 133 API entries](rust-route-inventory.csv) · [Inspect the baseline PR](https://github.com/NewWaveOwl/Factorio-Server-GUI-ReFactored/pull/1)

### Baseline and branch strategy

The compatibility baseline is [master at ca13cda](https://github.com/NewWaveOwl/Factorio-Server-GUI-ReFactored/commit/ca13cdaf70a62e8d36a5c6d86c6ca5583faa817d). It includes the [control room](https://github.com/NewWaveOwl/Factorio-Server-GUI-ReFactored/pull/1), [design and migration requirements](https://github.com/NewWaveOwl/Factorio-Server-GUI-ReFactored/pull/2) and [repository guidelines](../AGENTS.md). The [Go router](../src/api/routes.go) still has 133 entries, including aliases. Record the deployed release separately and repeat the comparison before cutover.

Changes since `ca4c416` affect Windows save recovery, dashboard refresh, save selection and the proposed access and mod workflows. The merged design describes future Rust behavior. Verify the current Go behavior independently in M0.

Develop one reviewable step at a time in `rust/` on `rust-development`. Open each PR against `rust-production`, starting from the reviewed plan at `f9aa706`. Each PR includes its tests, route dispositions, evidence and rollback instructions. Keep production releases independent until M8 approval. Review newer Go changes explicitly at each milestone.

Use the [screen index](app-design.md#screen-index) for acceptance tests. The approved [Figma screens](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=0-1) define the new dashboard and roles. The existing app also has backup, mod, user and maintenance workflows. Port those even where Figma has no screen yet. Keep the **Server / Flat 10** logo, app name and viewer/admin layouts. Use real status, empty, loading, stale and unavailable states everywhere the prototype uses samples.

## Delivery sequence

The evidence in each row is required before enabling that capability. Run game tests on disposable copies through M7. M2.5 is a feasibility decision for M6 and can run alongside M3. A failed telemetry experiment narrows the supported statistics without blocking core server management.

| Stage | Deliverable | Evidence required |
| --- | --- | --- |
| M0 · Compatibility | Pin deployed and repository revisions. Capture HTTP, WebSocket, launch and UI fixtures. Build a fake game process and benchmark harness. | Reproduce Windows timeout recovery and corrupt publication on copies. Record busy, denied, failed and empty lists, running save choices, GET side effects and vanilla/modded baselines. |
| M1 · Import | Build the workspace, CLI, dry-run inspection, versioned SQLite importer and per-configuration content discovery. | Import twice and compare IDs, roles, versions, hashes, login and settings. Keep sources unchanged. Test invalid paths, changed startup settings and failed discovery. |
| M2 · MVVM preview | Embed the dashboard, content summaries, VPN selection, first-owner setup, accounts, viewer passwords, admin requests and server 2FA. Limit writes to the isolated manager. | Use two servers with different policies and a second VPN device. Test revocation, recovery, request races, list retries and stale status. No game commands or writes to Go data. |
| M2.5 · Telemetry prototype | Use a disposable modded world to try player coordinates, one research sample and one production counter. Render one map layer and chart. | Record version compatibility, join requirements, save portability and cost. Decide which measurements to ship, defer or mark unavailable. Verify the dashboard works with the exporter absent. |
| M3 · Game processes | Instance setup, lifecycle, bulk actions, memory, autostart, watchdog, console, RCON and logs. Keep wipe and deletion disabled. | Run two copied games. Prove independent stop, both recovery event orders, corrupt ZIP rejection, crash recovery, limits and partial bulk failures. |
| M4 · Recovery and worlds | Deliver backup and restore first. Then settings, map preview and creation, save selection, upload/download, scheduling and retention. Enable destructive actions last. | Load a restored save in a separate instance. Test cross-instance restoration and interrupted writes. Prove destructive requests fail without a valid recovery point. Match preview and creation inputs against each surface’s catalog. |
| M5 · Versions and mods | Pinned versions and channels, download cache, installs, portal login, library, dependencies, presets, packs, sharing, manifests, mod settings and sync from saves. | Reproduce a modded world and refresh only the affected catalog. Test missing dependencies, canceled downloads, interrupted Apply, and a shared version still used by another game. |
| M6 · Live statistics | Optional Lua exporter, history, map, players, research, production, consumption, resources and local icon resolution. | Compare vanilla and modded values at matching ticks, force, surface and time window. Test mod absent, unsupported versions, paused games, world reloads and overhead on a large save. |
| M7 · Release candidate | Remaining admin screens, help, locale upload, diagnostics, Windows launcher, Linux startup, Docker images and upgrades. | Install and upgrade on clean Windows and Linux hosts and persistent Docker volumes. Test embedded assets, browser flows, accounts, packaging, restore and every route disposition. |
| M8 · Cutover | Rehearse rollback, then migrate one real instance in a planned maintenance window. Expand after the trial passes. | Reconnect players, verify the new save, complete a scheduled backup and restore it. Roll back a copy including progress made after the switch. |

### First implementation PR

Step 1 covers the test harness and a narrow slice of M1. Run this command from the [Cargo workspace](../rust/README.md) after building the CLI.

```text
refactored inspect --source <snapshot> --dry-run
```

Open a sanitized snapshot read-only. Report counts, conflicts, missing files, path escapes and unresolved references without printing sensitive values. A clean snapshot succeeds. A blocking conflict produces a nonzero exit and a useful report. Compare the source tree and database before and after both cases. Exclude listeners, live credentials, process control, migration writes and automatic downloads. M1 discovery runs in a later, explicit lab step. Dry-run inspection never launches Factorio or a mod.

### Step 2 · Go contracts

The [inventory test](../src/api/route_inventory_test.go) compares all 133 route definitions with the CSV. It does not execute the handlers. The [loopback tests](../src/compatibility/contracts_test.go) exercise selected reads, sign-in and admin status events against two temporary instances. [Rust tests](../rust/crates/manager/tests/legacy.rs) read the same fixtures. Keep this legacy admin contract separate from future viewer responses.

The [list tests](../ui/play/servers.test.mjs) distinguish busy, denied and failed reads from an empty result. Go's current UI retries a denial. M2 must clear restricted data when access ends. The [save tests](../ui/play/saves.test.mjs) cover the running game's selection.

[Step 3 evidence](rust-baseline.md) records the running build, GET audit, launch arguments, Windows recovery and local game and browser measurements.

### Step 4 · M1 import and discovery

The [importer](../rust/crates/manager/src/migration.rs) accepts a rebased version 1 catalog and standalone Go SQLite backup. The [migration](../rust/crates/manager/src/migration/001.sql) preserves the original records, records a source fingerprint and proposes memberships with activation and first-owner setup disabled. [Discovery](../rust/crates/manager/src/discovery.rs) runs only on explicit request, in a separate copy. [Regression tests](../rust/tests/migration.py) exercise both commands in CI. These CLI operations add no HTTP routes.

In the Windows lab, two copied Factorio 2.1.28 installations shared one pinned game build. Discovery produced 2,855 prototypes with base alone and 13,659 with 31 enabled mods including base. Both copied worlds ran 60 benchmark ticks after staging. Replay returned the identical receipt. The lab used synthetic manager accounts and metadata. Live database conversion, deployment and rollback remain gated by M8.

### Work breakdown

| Milestone | Existing router rows | Suggested PR boundaries |
| --- | ---: | --- |
| M2 | 18 | Owner setup and recovery, viewer access and 2FA, admin requests, dashboard and discovery |
| M3 | 15 | Process ownership, save/stop, bulk controls, limits and console |
| M4 | 28 | Backup and restore, world editor, save transfer, deletion safeguards |
| M5 | 71 | Versions, library and portal, dependencies and manifests, packs and save sync |
| M7 | 1 | Locale upload, then platform packaging outside the router |
| **Total** | **133** | Includes default-server aliases. Other contracts are listed separately. |

Estimate the remaining work after M2 using measured delivery time for a complete screen, an imported data set and a tested operation. Before scheduling cutover, also measure the largest world's copy, startup, save and restore times. Route counts describe coverage and cannot predict downtime.

## Architecture

Ship a modular monolith. Axum serves the embedded Leptos application, HTTP API and WebSocket endpoint from one origin. The browser uses Model–View–ViewModel (MVVM). The backend follows Clean Architecture, with application services calling domain rules and using interfaces for storage, process control and event delivery.

```text
Browser     Leptos View → ViewModel → client services → HTTP / WebSocket
                  ↑           ↑               ↓
                  └── signals ┴── typed browser models

Manager     Axum → application services → domain rules
                         ↓
               repository and runtime interfaces
                  ├── SQLx / SQLite and native files
                  ├── one Tokio actor per game instance
                  └── status and optional telemetry readers
```

### Cargo workspace

| Proposed path under `rust/` | Responsibility |
| --- | --- |
| `crates/domain` | IDs, permissions, lifecycle transitions and validation. Pure Rust with no web, database or operating system dependency. |
| `crates/contracts` | Versioned Serde requests, responses, errors and events shared with WASM. Separate viewer summaries from administrative data. |
| `crates/application` | Use cases, authorization, operation IDs, audit decisions and interfaces for repositories, process commands, time and status sources. Depends on domain rules. |
| `crates/manager` | Executable, CLI, configuration, tracing, Axum routes, session middleware, WebSocket transport, embedded assets and wiring of implementations. |
| `crates/storage` and `migrations/` | SQLx repositories for accounts, server memberships, requests, policies, mod relationships, operations and history. Transactional imports and native catalog/file adapters. |
| `crates/runtime` | Tokio actors, process identity, isolated content discovery, RCON, file operations, platform resource limits and backup scheduling. |
| `crates/web` and `assets/` | Leptos, WebAssembly, CSS, SVG and Canvas. Compile browser assets separately and embed them in the native executable. |
| `crates/telemetry` and `factorio-mod/` | Bounded snapshot ingestion, validation and aggregation. Version the optional Lua exporter independently. |
| `tests/` | Fixtures, fake game, compatibility, browser, integration and recovery suites. Keep real saves and proprietary assets outside the repository. |

Keep dependencies pointing toward domain rules. The manager wires adapters into application interfaces. SQLx rows, process handles, private configuration and credentials stay native. Build the web crate independently in CI to catch native dependencies leaking into WASM. Pin the Rust toolchain and lockfile. Introduce each crate when its first use case lands.

## MVVM frontend

[M2.1 viewer preview](../rust/crates/web/README.md) runs independently of the native manager. Its first slice covers server selection, refresh, summary metrics, recent activity and online players using local samples.

[M2.2 reusable components](../rust/crates/web/README.md#m22--reusable-components) provide the Figma theme, shared controls, panels and metrics. The overview exercises these components in Chromium and WebKit.

[M2.3 dashboard navigation](../rust/crates/web/README.md#m23--dashboard-navigation) connects six responsive, read-only sample pages with fragment links, browser history and player selection.

The [embedded M2 lab](../rust/DASHBOARD.md) continues the dashboard implementation checklist in the same executable as the offline Rust manager. These steps are available behind the `dashboard` feature for bulk review.

| Step | Review scope |
| --- | --- |
| M2.4 | Dashboard ViewModel, server selection, versioned snapshot reads, discovery counts, archive and mod summaries, retry and empty states |
| M2.5 · Accounts | First owner, imported memberships, local recovery, viewer and account passwords, per-server 2FA, admin requests, role and session enforcement |
| M2.6 | Display-only interface selection, local administration, explicit HTTPS destination, peer ranges and policy revocation |
| M2.7 | Embedded Leptos assets, Axum API, WebSocket status, optional read-only status input and resynchronization |

The separate **M2.5 telemetry prototype** in the roadmap is an M6 feasibility experiment. It requires a disposable game and client trials. The embedded lab shows unavailable reports until game telemetry exists. It never substitutes the static preview's samples.

**Remaining qualification.** Rehearse a real second VPN device and a trusted status publisher before live use. This lab starts every import private pending explicit review. Automatic restoration of verified Go network rules requires a trustworthy mapping to a live interface. The current preview leaves the game, the source snapshot and the M1 lab unchanged.

A screen owns a ViewModel for its lifetime. Key cached data by instance identity, access scope and content revision. Discard responses that refer to a previous session or selection. Shared session and connection services live at the application root. Screens consume the same event stream without opening a socket per widget.

| Layer under `crates/web/src/` | Responsibility | Example |
| --- | --- | --- |
| `models/` | Represent validated data and freshness in plain Rust. | `ServerSummary`, `StatusSample`, `PlayerPosition` |
| `services/` | Fetch typed snapshots, send authorized requests, decode events and manage reconnects. Provide fake implementations for tests. | `ServerClient`, `SessionClient`, `EventStream` |
| `viewmodels/` | Own reactive signals, derived display state, form validation, pending operations, errors and user commands. | `DashboardVm`, `ServerVm`, `LiveMapVm` |
| `views/` | Bind Leptos components to read-only signals and invoke ViewModel commands. Keep network calls and business rules out of views. | Overview, server detail, research, users |
| `components/` | Reusable visual elements with typed inputs and callbacks. | Status badge, map canvas, chart, confirmation dialog |

### Screen contracts

| Screen | What the ViewModel owns | Acceptance test |
| --- | --- | --- |
| Overview and VPN | Selected server and monitored interface, current summaries, source age and reconnect state | Switching A to B while A is loading never replaces B with A's response. Changing the monitored VPN leaves host policy untouched. |
| Sign-in and accounts | Session, role, visible actions, validation and recovery messages | Revoking an admin clears restricted state and closes privileged subscriptions. Reloading cannot restore cached admin data. |
| Admin requests | Pending account, private handoff, status and separate reviewer actions | Verification alone leaves the viewer read-only. A server switch clears the code, queue and pending reviewer decision. |
| Viewer and manager sign-in | Viewer challenge, account login, enrollment and effective policy | Access to one server never unlocks a different server with stronger requirements. |
| Server setup | Server details, access policy, modpack, initial world and review | M3 uses existing verified inputs. M4 adds map, upload and backup options. M5 adds pack selection. Canceling review creates no instance. |
| Server control | Selected save per server, proposed memory cap, confirmation and operation progress | A double click produces one operation. A timeout keeps the last confirmed game state visible with an error. |
| Worlds and backups | Draft settings, preview identity, restore destination and confirmation | Changing seed, surface, settings or catalog invalidates the preview. Changing destination resets confirmation. |
| Mods and versions | Desired and installed versions, dependency conflicts, staged changes and progress | A missing dependency blocks Apply and leaves the installed set intact. |
| Map, research and production | World, force, surface, selected player, time window and chart data | Changing world or rewinding the save discards incompatible samples. Missing data displays as unavailable. |

**Example flow** — In M3, an administrator clicks **Save and stop**. The view calls `ServerVm.save_and_stop()`. The ViewModel marks that instance pending and the client sends its ID and an operation key. Axum authenticates the request. The application checks role and ownership and dispatches to the instance actor. The actor confirms a fresh save and process exit. The ViewModel displays **Stopped** only after receiving authoritative confirmation. A timeout displays the failure and never triggers a kill.

Test ViewModels with a fake client, a controllable clock and deterministic events. Cancel subscriptions on disposal, discard late responses and resynchronize after sequence gaps. Browser tests cover keyboard navigation, focus, empty, loading, stale and error states, and the Figma layouts at 390 px and 1160 px. Review a working chart, map interaction and initial WASM load in M2 or M2.5 before expanding the UI.

**Dashboard refresh** — Only a successful empty response means **No servers**. Show loading before the first result. On busy (409) or transient failure, mark authorized results stale and retry after five seconds with only one refresh in flight. Cancel previous refreshes on session changes.

**Revocation during refresh** — The [Go list helper](../ui/play/servers.mjs) treats 401 and 403 as retryable, and the [view](../ui/play/index.jsx#L143-L164) retains prior results when the list fails after a successful session check. In M2 simulate losing access between these two calls. Require the ViewModel to immediately clear affected data, actions, pending replies and subscriptions on denial or sign-out. Require fresh authorization before showing cached results again.

**Save selection** — Match the [selection rules](../ui/play/saves.mjs). For a running game show the server’s choice, falling back to **Load Latest** if the file is missing. For a stopped game prefer a valid local selection, then the persisted choice, then **Load Latest**. Use the same selection for individual and bulk starts. Test removal of a selected file during refresh.

## Status and process ownership

### M2 preview data

[Go stores running state in memory](../src/factorio/server.go). The [catalog](../src/factorio/manager.go) describes configuration and the last selected save. A catalog alone cannot establish whether a game is running.

1. Import a snapshot for the server list. Start with **Unknown** for process state. Use explicitly labeled event replay only in tests and demos.
2. For live preview on an isolated host, use an optional adapter that reads a versioned status snapshot published by a test build of Go to a dedicated, access-controlled directory. Go replaces each snapshot atomically. Rust gets read-only access to that directory, with no command channel or administrator credentials. Keep this adapter disabled by default. If unavailable, retain **Unknown** and defer live status until M3.
3. Each event carries a schema version, source, instance ID, generation, sequence and observation time. Record receipt time locally. Reject duplicates and old generations. On a gap request a fresh snapshot. After three missed heartbeats mark the last reading **Stale**, show its age and disable dependent actions. Never infer **Stopped** from a lost connection.
4. At M3 handoff, stop the Go feed for that instance. Only its Rust actor may publish authoritative process state after verifying ownership. Never merge two owners' events. Validate the transition with out-of-order events and a manager restart.

### M3 runtime

The [M3.1–M3.7 lab and verification guide](../rust/crates/runtime/README.md) covers the lifecycle, copied game processes, loopback RCON, staged save publication and Windows process caps. M3.6 adds per-game autostart, RCON health checks and independent bulk actions. M3.7 adds a local administrator console and bounded live logs. A world change invalidates status and player queries and ends the old log stream. The lab creates isolated worlds. Production admission, durable recovery across manager restarts and authenticated dashboard dispatch remain separate integration work.

**One owner per instance.** Give each server its own serialized operation queue, process handle, generation ID and bounded event stream. Reject conflicting operations as busy. Coordinate shared installs and catalog writes across instances. Persist operation IDs so retries cannot start a second game. After a manager crash, validate process identity, ports and ownership before resuming. If uncertain, block startup and report the conflict. Never target the default game for an unknown ID.

**Process lifecycle.** Track stopped, starting, running, saving, stopping, failed and unknown. A restart waits for a confirmed stop and process exit. Bind RCON to loopback. On Windows, require a fresh engine save completion from the same game generation before quitting. Reject stale output and chat lookalikes. On timeout or disconnect leave the game running and report the failure. Never escalate automatically to kill. Test Linux shutdown separately. Preserve the per-instance Windows [Job Object](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) limit for the game and generator, including zero for inherit, and check the effective cap. Report unsupported platforms explicitly. Explain that the cap limits usage without reserving RAM.

**One or all.** Capture the selected save for each stopped instance before bulk start. Validate each selection against that instance. Leave running games alone. Bulk stop reports saved, stopped, skipped and failed games individually. Do not let one timeout block all unrelated games.

**Recovery from interruption** — Journal the operation ID, instance identity, generation and phase before triggering an external effect. On retry return the recorded result or reconcile current state. Serialize operations within each actor and use a separate lock for shared versions and catalog changes. Keep slow clients off the actor's command queue. On event overflow request a fresh snapshot. Recheck permissions before queued commands execute.

### Windows save and recovery contract

Use the [Windows tracker](../src/factorio/server_windows.go) and [event-order tests](../src/factorio/stop_windows_test.go) as compatibility fixtures. Treat the Linux [shutdown path](../src/factorio/server_linux.go) separately and retain custom glibc launcher tests.

1. Route the Save button, stop, restart and console `/save` or `/server-save` through one instance reservation. Confirm the loaded world and normalized destination. Track the process generation, RCON connection and request ID. Distinguish manual starts from autosaves. Reject overlapping or ambiguous cycles, unrelated replies and chat text. Ask for explicit confirmation before force kill.
2. Match the manual start path and engine completion. A rejection, failed save, lost connection or timeout cancels shutdown. Reproduce the 90-second Go timeout with a fake clock. A late completion must never satisfy a retry.
3. After a timeout, stage every subsequent save for that game process in a fresh `.fsm-save-*` directory on the destination volume. Wait for both the matching path's complete engine cycle and the matching RCON acknowledgment in either order. Test acknowledgment before, during and after the cycle. Exclude staging paths from save lists, Load Latest, backup selection and automatic cleanup.
4. Before replacing a save, validate the staged regular file, archive structure and required level data for the pinned version. Reject empty, truncated, corrupt or oversized entries. Read required entries fully within limits and verify integrity. Preserve the previous playable copy until publication succeeds. Retain unconfirmed files for operator review. Recheck ownership, publish, then send `/quit` only if requested. Wait for process exit before reporting **Stopped**.

**Recovery gap in the Go baseline** — [Publication](../src/factorio/server_windows.go#L123-L141) opens and closes a [matching ZIP entry](../src/factorio/save.go#L31-L54) without reading its contents. In an isolated test, a ZIP with an empty `world/level.dat` replaced a valid fixture. Add this case to M0 and require M3 to reject the replacement, keep the original byte-for-byte and send no quit command. Rehearse a locked destination and an interrupted rename as well.

## Mod compatibility

M1 discovers each server’s content on isolated fixtures. M2 reads the versioned catalog without launching a game. M2.5 checks save-specific data. M4 uses the catalog for map editing, M5 refreshes it after mod changes and M6 resolves statistics against it. Preserve unaffected features when scripted data is unavailable.

1. **Discover the active configuration.** Use the server's pinned Factorio executable in an isolated working directory with the same enabled mods, versions, DLC and startup settings. Use [Factorio's prototype dump](https://wiki.factorio.com/Command_line_parameters) where supported. Respect the [settings, prototype and runtime stages](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html). Use a version-compatible runtime adapter for save-specific surfaces and scripted behavior. Never execute mod Lua in the manager process.
2. **Build one catalog per configuration.** Key entries by prototype type and internal name. Keep localized names, icons, dependencies, constraints and supported operations. Invalidate cached data when the binary, mod files, enabled set or startup settings change. Keep runtime observations scoped to the instance and save. If discovery fails, mark stale data and block affected writes until revalidated.
3. **Generate the editor from the catalog.** Show planet and surface choices with their applicable [map generation settings](https://lua-api.factorio.com/latest/prototypes/PlanetPrototype.html). Expose frequency, size and richness only where the [autoplace control](https://lua-api.factorio.com/latest/prototypes/AutoplaceControl.html) supports them. Use the same catalog for browser controls and backend validation. Preview and create with the same seed, mod set and settings. Invalidate the preview if inputs change. Never assume a planet supports a custom starting location or that a setting changes already generated terrain.
4. **Respect setting scope.** Render typed inputs with the declared defaults, allowed values and ranges. Distinguish [startup, runtime-global and per-player settings](https://lua-api.factorio.com/latest/classes/LuaSettings.html). Indicate when a restart is required. Preserve unknown fields and opaque mod data during edits, imports and restores.
5. **Carry content into the dashboard.** Resolve added technologies, science packs, items, fluids, resource statistics and icons by their actual IDs. For custom scripts without a supported interface, show what is unavailable and allow a dedicated adapter. Keep unaffected features usable.

**Release test** — Run a vanilla instance and a modded instance side by side. Include a new resource, a planet or surface, a control without richness, a startup setting that changes content, a modded technology and a scripted feature without an adapter. Verify discovery, preview, creation, load, statistics and a settings round trip. Change the mod set and repeat. Fail the test on cross-server leakage, lost values, obsolete controls or silent replacement with vanilla defaults.

## Access and VPN behavior

See the [screen index and admin request walkthrough](app-design.md) for the viewer and administrator flows.

[The merged Go panel](../src/api/play.go) allows guests to perform some game actions in `everyone` mode. In Rust the network policy controls admission, and a manager role on the target server controls game operations. Keep in-game Factorio administrators separate.

| Action | Allowed VPN viewer | Signed-in manager admin |
| --- | --- | --- |
| View statistics, player map and approved summary fields for shared servers | Yes | Yes |
| Browse installed mod names, versions and save/backup history | Filtered metadata only | Full details on authorized servers |
| Switch monitored VPN, server, surface, player or chart interval | Local preference | Local preference |
| Request admin access and check the decision | Own request only | Review requests for the selected server |
| Change server VPN or sharing rules | No | Only from a trusted management address or localhost |
| Start, stop, restart, save, create a map, change memory or edit settings | No | Yes |
| Read raw logs, manage users, access console, download saves, manage mods and backups | No | Yes |

**Scope** — Bind permissions, requests, policies, history and subscriptions to a stable instance identity. The [Go catalog](../src/factorio/manager.go#L477-L495) can reuse a deleted server’s display ID. Test deletion and recreation with the same number. A new instance must inherit no prior grants, requests or streams. Require authorization on both source and destination for cross-instance restores. Require separate host permission for shared installations and host-wide operations.

**Account lifecycle in M2** — Support sign-in, logout, account listing, creation, promotion, demotion, banning, reinstatement, temporary passwords and removal. Protect the last active administrator and owner, including concurrent changes. Verify the acting administrator for sensitive changes. End affected sessions after a reset, ban, demotion or removal. Require temporary passwords to change at next sign-in.

Preserve recognized roles, give regular users viewer permissions and flag unknown roles for review without granting management rights. Provide local recovery for an authorized host operator with the manager stopped. Record the operator, action, scope, result and time without secrets. Test recovery on an isolated installation before enabling network sharing.

- Import `private` as trusted-host access only and `admins` as administrator login only. Convert `everyone` to viewer-only sharing on the existing validated network. An eligible peer gains read access only to the explicitly shared instances. Never widen a network. If the trusted management address is missing, keep recovery local and display a setup warning. Missing, malformed or ambiguous adapter rules keep sharing off until reviewed.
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
| Code issued | Generate an unpredictable six-digit code with a secure random source. Display it once to the requester for private handoff. Keep it out of persistent browser storage. Store a keyed verifier, keep the key separate from the database and exclude codes and passwords from admin responses, URLs and logs. Use a separate session-bound status lookup. |
| Waiting for review | Require an authorized admin on the same server to enter the code received over a trusted private channel. Enforce a 15-minute lifetime and a proposed three failed attempts per request across all reviewers. Limit submissions and retries separately. Use the server clock. |
| Verified | Consume the code atomically. Require the reviewer to confirm the sender’s identity and reauthenticate before approval. A code match alone grants no rights. Bind the decision to the verified request, reviewer and server. |
| Approved | Activate only the pending account for this server in a single transaction. Require a fresh password sign-in and any server-required authenticator enrollment and verification. Never reuse the request code as a sign-in factor. Keep the original viewer session read-only. |
| Declined, locked or expired | Grant no rights. Invalidate the code and retire pending credentials. Permit a new request subject to rate limits. Never reopen a terminal request. |

Follow the [OWASP guidance on single-use codes](https://cheatsheetseries.owasp.org/cheatsheets/Multifactor_Authentication_Cheat_Sheet.html) and [per-request authorization](https://cheatsheetseries.owasp.org/cheatsheets/Authorization_Cheat_Sheet.html). Record request, reviewer, account, server, timestamp and outcome without secrets. Reject self-approval, duplicate submissions, banned accounts, revoked reviewers and cross-server actions.

**Acceptance tests.** Exercise both 2FA states, password length boundaries, leading zeroes, code replay, expiry at 15 minutes and a third failed attempt after reconnecting. Race two verifications and opposing decisions. Confirm only one outcome commits, an existing username cannot be claimed, and a pending viewer cannot reach admin APIs or subscriptions.

## Migration contracts

The [CSV](rust-route-inventory.csv) has one row per Go `apiRoutes` entry. `Go ServerOff` records the existing middleware flag. Recheck running-state requirements in each Rust operation. The target columns describe proposed behavior. Admin access always requires authority over the target resource. New workflows below are outside the original 133 rows. `Viewer summary` means a filtered response. `App metadata` is limited to the admitted dashboard. `Own session` only affects the caller.

Use versioned routes under `/api/v1` and explicit server IDs for game operations. Identify callers before consolidating aliases. Record replacement paths, tests and PR links as work lands. For privileged operations enforce target identity, current role, lifecycle and recovery requirements in the application service regardless of the old middleware flag. Never restore guest writes through a legacy alias.

### GET requests and side effects

Eight legacy GET entries explicitly request a change. The [M0 sweep](rust-baseline.md) found ten additional reads that can initialize or rewrite database rows, directories or files.

| Go routes or actions | Rows | Required Rust behavior |
| --- | ---: | --- |
| Scoped and default save creation and removal | 4 | Use `POST /api/v1/servers/{id}/saves` and `DELETE /api/v1/servers/{id}/saves/{name}`. |
| Default stop and kill | 2 | Use explicit server IDs and POST. Require separate force-kill confirmation. |
| Manager and portal logout | 2 | Use separate POST requests for the caller's session and the administrator's portal logout. |
| Default and scoped configuration | 2 | Read without repairing paths or creating an INI. Offer a separate administrator action for repairs. |
| List presets | 1 | Treat an absent preset directory as an empty collection without creating it. |
| Manifest and preview | 2 | [GetManifest and PreviewApply](../src/factorio/mod_deploy.go) can call `EnsureManifest`. Return an empty in-memory manifest for a known server with no record. Show a missing-manifest warning in preview and block Apply until an explicit update. |
| Scoped and default installed mod lists | 2 | [The Go loader](../src/factorio/mod_modSimple.go) can create `mod-list.json`. Return a computed default or missing state without writing it. |
| Pack list, pack download and pack contents | 3 | [Pack discovery](../src/factorio/mod_modpack.go) can initialize directories and files. Return an empty collection for an absent library and a missing-resource error for an unknown pack. |

Retire the eight explicit actions with client migration instructions and no redirect that performs a write. Keep the seven reads as GET. Run each twice on a read-only fixture. Compare domain rows, session state, file hashes and directory listings before and after, including failed requests. Keep audit output in a separate sink. Reject unknown IDs before deriving defaults.

| Contracts outside that table | Destination and test |
| --- | --- |
| Owner setup, account roles, viewer passwords, server 2FA and requests | M2. Test first-run races, imported owners, code lifecycle, login, enrollment, bans and permissions after reconnect. |
| Per-instance content catalog and supported controls | M1 discovery, M2 read models, M4 editor, M5 refresh and M6 statistics. Test invalidation and isolation across configurations. |
| Viewer history and mod summaries | M4 and M5. Add dedicated projections for shared servers. Keep raw save, backup, mod and download APIs admin-only. Test that paths, secrets and download links are absent. |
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
| [Users](../src/api/auth.go) and [mod tables](../src/factorio/mod_library_models.go) in SQLite | Preserve user IDs, roles, base64-wrapped bcrypt hashes, assets, presets, manifests, item flags and settings blobs. Report the proposed mapping from legacy roles to server memberships. Block activation on unresolved ownership or expanded privileges. Test a fixture login. Expire old cookies and require fresh sign-in. |
| Access policy and account state | Preserve existing owners, bans and configured viewer and 2FA restrictions where present. Reject ambiguous policies before activation. Never reopen first-owner setup for an imported installation. Invalidate pending requests and old sessions at handoff. |
| Instance files and shared library | ZIPs, INI, settings JSON, in-game admin lists, mods, packs, mod settings, logs and localizations. Preserve unknown settings and exact installed versions. |
| Data directory backups | Cross-instance restores, schedules, pinning, retention and names. Keep deletion disabled until a restore test succeeds. |
| Portal and RCON credentials | Import only from protected local storage at activation or require re-entry. Never commit credentials, snapshots, real player data or game binaries. |

**Storage ownership** — Keep one authoritative store for each record. Use the staged native catalog for instance configuration, native files for Factorio settings and saves, and SQLite for manager accounts, mod metadata, operations and history. Use a journal to reconcile file publication and database transactions after interruption. Compare the recorded and actual state on restart before resuming. Keep dry-run inspection separate from the importer.

## Worlds, backups and mods

### M4 recovery before deletion

The [M4 local manager](../rust/WORLDS.md) implements this sequence in a private lab. It reuses M3 for disposable game launches. The 28 M4 router inventory entries remain planned for authenticated integration. The local admin commands expose no HTTP routes or viewer data.

1. Create and verify a backup of a stable save using the same archive checks as recovery publication. Record its source instance, world, timestamp, game version, mod manifest and file hash. Preserve an independent recovery copy outside the affected instance root. Treat the backup schedule and pinned metadata separately from save ZIPs.
2. Restore as a new save in a clean, stopped destination with the required binary and mods. Preserve the source and any existing destination saves. Start the isolated game, check the world and join, save and restart. Demonstrate that a failed restore leaves the prior destination playable. Test pinned backups and retention across a restart.
3. Add map preview and creation with identical validated inputs, mod set and memory cap. Stage uploads and settings changes. Reject path escapes, oversized or corrupt archives and unexpected overwrites. Publish only complete results. Preserve unknown settings.
4. Enable wipe, instance deletion, save deletion, backup deletion and retention pruning only after restore tests pass. Recheck target identity, scope and recoverability at execution. Require a verified recovery point outside the deletion set for affected game data. Block removal of the last usable recovery copy. Require stopped games for wipe and instance deletion. Show the scope to the administrator and invalidate confirmation if the target changes. Apply retention only after a successful replacement backup.

### M5 versions and mod management

The [M5 workshop and verification guide](../rust/WORKSHOP.md) covers the isolated implementation on `rust-m5`. The embedded Leptos interface and Axum commands operate on a private copy. Use the M3 ownership marker and M1 discovery to verify changes. Connect M2 account authorization and M4 setup to these operations during integration. Preserve the Go route inventory as a baseline until each replacement or retirement is reviewed.

Keep installed binaries pinned by version and shared assets reference-counted or checked for use before removal. Resolve dependencies against the selected Factorio version and active expansions. Preview additions, removals and conflicts before Apply. Stage downloads and settings away from the active mods directory. Apply to a stopped target, verify files and update the manifest under a journal. Cancellation or failure must preserve the last playable set. After a successful Apply, invalidate affected catalogs and previews and rediscover content before accepting further edits. Test a missing portal dependency, shared asset deletion, interrupted Apply and complete reconstruction of a modded world.

## Live game data

The [M6.0–M6.10 review guide](../rust/TELEMETRY.md) covers the isolated dashboard, exporter, history, player map, research and production reports. M6.6 adds logistic stock and surface resource measurements. M6.7 resolves local icons from verified discovery catalogs. M6.8 pairs a dashboard instance with the M3 supervisor and follows its launches automatically.

**M6.9** covers the real-client join, mod mismatch, travel, respawn, terrain alignment, achievement storage and same-tick comparisons. **M6.10** covers matched update timings and separate dedicated server I/O and retention checks. See the [Windows Factorio 2.1.28 results and repeatable trials](../rust/tests/m6/README.md). Keep the exporter opt-in. Repeat these checks on copies of the target installation and active world before production deployment.

**M2.5 experiment** — Record the exact game build, enabled mods, world size and baseline update time. Test with and without the exporter on matching copies. Capture one sample per feature and compare it with the game at the same tick. Test joining with clients that match all other mods and differ only in exporter installation. Check whether the save reopens without the exporter. Keep an untouched original for every trial.

**M6 delivery** — Use the owning manager's status for process health. Restrict raw logs to administrators. Document the tested versions, multiplayer requirements, achievement implications and save portability before enabling the exporter on any real world. Never inject console scripts or install a mod automatically.

- **Map and players.** Use [LuaPlayer](https://lua-api.factorio.com/latest/classes/LuaPlayer.html) physical position and surface for markers. Prototype a bounded cache of charted terrain per force and surface. Verify marker alignment after travel and respawn. If only coordinates are available, show coordinates and hide the terrain layer.
- **Research.** Read [LuaForce](https://lua-api.factorio.com/latest/classes/LuaForce.html) current technology, progress and queue. Handle no active research, repeatable technologies and modded science packs. Match the [Research screen](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=12-507).
- **Production and resources.** Start with per-surface item and fluid [flow statistics](https://lua-api.factorio.com/latest/classes/LuaFlowStatistics.html). Compare production and consumption with the same time range in Factorio. The [Resources view](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=28-1102) must distinguish production rates from stock or remaining ore. Leave unmeasured quantities unavailable.
- **Transport.** Test server-only [script output](https://lua-api.factorio.com/latest/classes/LuaHelpers.html#write_file) with a schema version, world identity, sequence and tick. Read bounded complete snapshots. Reject incomplete, stale or oversized data. Reset history boundaries on a new save or tick rollback. Limit retention and aggregate older points. Start with a two-second player refresh and ten-second statistics refresh, then tune against measured game update time.
- **Icons.** Resolve technology, item and fluid icons from the operator's installed game and enabled mods. Cache only approved icon IDs and provide neutral fallbacks for missing assets. Keep proprietary game graphics out of Git, installers and container images. Review permissions before making assets available beyond the private deployment.

## Performance targets

These are initial engineering targets for review. M0 records the Go baseline and test hardware. M2 measures the first Rust build. Confirm or revise targets with recorded evidence before release. Keep the same hardware, browser, VPN path, game versions, mods and saves for comparisons. Report sample counts, median and 95th percentile (p95).

| Metric | Proposed acceptance target | Measurement |
| --- | --- | --- |
| Cold dashboard | First usable Overview within 3 seconds at p95 | 30 cold loads on the reference VPN client. Record compressed WASM and asset sizes. |
| Local UI response | Within 100 ms at p95 | 100 server selections or chart changes with cached data. Measure input to painted response. |
| Status delivery | Within 1 second at p95 | 100 changes from manager receipt to browser display with two games and five viewers. Account for clock offset. |
| Process supervision | No duplicate game processes or false save confirmations | 100 fake-child start/stop cycles including injected failures. Repeat critical cases with real copied games. |
| Exporter overhead | At most 5% increase in p95 game update time | Compare matched 30-minute runs on a large modded save after warm-up, with exporter off and on. Reduce sampling or defer costly features if exceeded. |
| Manager resources | Set CPU, memory and storage limits from M0 measurements | Track manager and game processes separately over the 24-hour trial. Investigate continued growth after caches and retention stabilize. |
| Recovery window | Establish an approved time limit before production | Time full copy, import, first join, save, restore and rollback on the largest world. Reserve time to revert within the maintenance window. |

## Verification and release

Run formatting, Clippy, workspace tests, the WASM build and browser tests in CI. Run native process tests on Windows and Linux and a container smoke test with persistent volumes. Keep real binaries and modded saves in an isolated private test environment. Build release artifacts on the fork with publishing disabled for test branches.

| Check | Required evidence |
| --- | --- |
| Each milestone PR | Relevant Rust tests, unchanged Go compatibility checks, route diff, documented deviations and sanitized test output. |
| Browser and access | ViewModel tests with fake services, real browser journeys for each role, direct HTTP and WebSocket denials, a second VPN device and revoked sessions. |
| Native and packaging | Boot a single embedded Windows x64 executable and Linux binary without a development toolchain. Recreate the Docker container with persistent volumes. Check startup paths, permissions and upgrade recovery. |
| Release review | Record the tested revision, checksums, compatibility matrix, measured budgets, unresolved issues, support instructions and rollback rehearsal. Keep test publishing disabled. |

| Failure to rehearse | Required result |
| --- | --- |
| Viewer submits admin actions, changes VPN preference or keeps a socket after revocation | No mutation. Revoked stream closes. No sensitive fields in responses. |
| A server number is reused or a user switches servers during approval | Old grants and requests do not carry over. The new target enforces its own viewer password and 2FA. |
| Recovery ZIP contains an empty level, the target is locked or a late cycle arrives | Preserve the last good ZIP. Do not quit. Show a per-instance recovery error. |
| Startup settings change a modded resource during preview | Discard the obsolete preview. Refresh affected controls only. Preserve unknown settings. |
| Two simultaneous starts, manager crash, reused PID, invalid target or unavailable RCON | At most one game per instance. No command reaches another game. The operator can see unresolved state. |
| Chat mimics save completion, disk fills, engine hangs or process exits mid-save | No false success, unattended kill or lost last good save. A restart cannot race shutdown. |
| Invalid ZIP path, interrupted mod update, missing version or failed restore | No writes outside the stage. Existing playable data remains usable. |
| Exporter stops, player changes surface, save rewinds or client reconnects | Clear stale or missing status, correct surface and no mixing of histories. |
| Backup or VPN policy is imported twice | No duplicate jobs, widened sharing or resurrected users. |

### Rehearsal, switch and rollback

The [M8 Windows runbook](../rust/CUTOVER.md) covers the single-instance handoff, private dashboard and return to Go. The [dashboard tests](../rust/tests/dashboard.py) exercise authorization, stale commands and backup publication. The [migration tests](../rust/tests/migration.py) cover Windows database paths. Keep the remaining fleet and retirement gates separate from the first live switch.

1. Record the installed Go release, active games and latest save per game. Test the old release against a restored copy. Measure copy time, restart time, disk headroom, baseline memory, CPU and game update time. Confirm the downtime and performance limits during rehearsal.
2. Run the Rust candidate for a proposed 24-hour trial on isolated copies, including a backup cycle, two simultaneous games, a second VPN client, a modded save and a manager restart. Compare against baseline. Resolve unexplained regressions before switching.
3. Schedule a maintenance window after review. Pause new writes and scheduled work. Save and stop the selected game with confirmation. Disable its Go autostart, backup schedule and watchdog ownership. Confirm that Go cannot restart or modify the migrated instance after a host reboot. If the old manager cannot isolate it, stop the old manager and its games cleanly for a whole-host switch. Never share writable databases, roots or schedulers between managers.
4. Take the final snapshot and verify it. Import to the candidate root, apply production bindings and start one game with sharing restricted. Keep the same Factorio version and mod set. Keep the optional exporter off during this first handoff. Check admin login, player join, viewer permissions, logs, save, restore on a copy and restart. Re-enable sharing, schedules and autostart deliberately. Expand one game at a time.
5. **Rollback triggers** include failed login or join, inconsistent data, an unauthorized write, missing save confirmation, repeated crashes or unacceptable performance. Disable Rust writes and autostart, preserve diagnostic data, save if safe and release its ports. Archive all new saves and configuration changes separately.
6. Restore the known-good Go installation and data into its original isolated layout. Validate the newest post-switch save with matching mods and binary on a copy before carrying it back. If incompatible, retain both versions and get explicit approval before discarding progress. Restore with sharing off. Reconcile role, ban and password changes made under Rust before enabling access. Keep management local if Go cannot enforce the migrated restrictions, including 2FA. Never restore guest edits automatically. Verify join, save, backup and administration again.

**Completion criteria** — All inventory items and new contracts have linked tests and a reviewed disposition. The mod compatibility release test and account recovery rehearsal pass. Approved dashboard flows work against real data or clearly report unavailable features. The release installs without Go or Node on the host. A rollback preserving new progress has been demonstrated. Only then retire the old build pipeline and archive its source under a release tag. Keep each PR unmerged until its tests and review are complete.
