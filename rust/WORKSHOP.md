# M5 · Mods and Factorio versions

The workshop is a loopback administrator tool for the Rust migration. Use a private, quiescent, sanitized [M1 source snapshot](README.md#snapshot-contract). It makes an isolated working copy. Never give it a live installation, an existing M1 receipt directory or a public listener. Only run trusted executables and mods. The temporary game process runs with the OS permissions of the manager. The working directory provides isolation of game data, not an OS sandbox.

## Try it

From `rust/`, use the pinned toolchain, Python 3.13, the wasm32-unknown-unknown target and wasm-bindgen-cli 0.2.131. On Windows use `target/release/refactored.exe`. Choose fresh source and lab directories.

```sh
rustup target add wasm32-unknown-unknown
cargo build --locked --example fake_discovery
python crates/web/workshop/build.py
python -c "import sys; sys.path.insert(0,'tests'); from workshop import fixture, Path; fixture(Path('target/workshop-source'))"
target/release/refactored workshop --source target/workshop-source --lab target/workshop-lab --trust-game
```

Open the private URL printed in the terminal. Its fragment grants full local administrative access until the process exits. Keep it out of logs, screen captures and shared messages. The synthetic executable only emulates discovery. Real save reconstruction requires a real 2.x game and a compatible save.

1. Select server 1. The first preview reports a missing manifest. Reading it creates nothing. A failed server switch hides all edits until you refresh or select a server that loads successfully.
2. In **Library**, stage example 1.0.0. Review the change and choose **Apply & verify**. The generation advances only after discovery succeeds.
3. Inspect **Settings**. Change a declared value and apply again. Switch servers to verify isolation. **Roll back** restores the previous mod directory and version and runs discovery again.
4. In **Collections**, save the current draft as a preset or pack. Load a collection, edit the draft and save under the original name to replace it. Sharing requires **Enable local link**. The link includes only the mod ZIPs and settings available when you enable it. Later uploads stay private. Enable sharing again to issue a new link with the current files. Links created by earlier workshop builds lack a file list and must be re-enabled. Check redistribution rights before sharing. Replacing, deleting or revoking a pack invalidates its link. Existing Go name-based links are never published automatically.
5. In **Versions**, enter an exact version and upload a trusted distribution with one top-level folder. Windows uses the manual ZIP. Linux can also cache the headless tar.xz from Factorio. Install it and pin an exact version or explicitly select an installed stable or experimental release. Channels do not auto-upgrade. Installation checks the package layout and base metadata. Apply verifies the executable version and discovers content on the target platform.
6. In **Saves**, inspect or stage the exact mod versions. **Resolve locally** searches the library for missing dependencies. **Fetch missing** requires portal access for absent releases. Resolve any conflicts before Apply. Save sync keeps the draft's startup settings. A save header cannot reconstruct missing mod artifacts or prove that the game will load.

Stop the manager and reopen with `target/release/refactored workshop --lab target/workshop-lab --trust-game`. Keep the lab at the original path on a filesystem supporting hard links. It contains a copy of private server data. Budget space for the source copy, library, old generations and temporary game directories.

## State and recovery

- The input remains read-only. Initialization copies the tree, rebases the INI and disables autostart, visibility and watchdogs via M1. It reads Go SQLite assets, presets and desired manifests, installed ZIPs, local packs, bundled expansions and cached distributions. Package unpacked mods first. Duplicate versions with differing content fail closed.
- The copied SQLite database remains a legacy reference. The workshop uses a private atomic `state.json` for versioned drafts, library references, installed manifests, generations and catalog pointers. No Go writer may operate on this copy. Retain the entire lab for recovery. A normal Cargo build exposes only the API. The build script above embeds the Leptos UI in the manager.
- A single writer owns the lab. A stale revision fails. Apply requires an explicit draft and takes M3's `.runtime-owner` reservation on the selected game. Never clear a foreign marker. Staging rechecks content digests and dependencies, copies opaque files and preserves unknown mod list fields. The operation journals the instance, generation and transaction before replacing files. It checks the current configuration for rollback eligibility before replacing it. Disabled entries may retain a pinned version without a ZIP. Enabling such a mod requires its artifact. Apply retains the old mods, catalog and INI and publishes the new state after M1 discovery. A failure restores the old state. Startup reconciles an interruption using the transaction ID, lease identity and commit record. An old preview is valid only for its matching server, generation and discovery fingerprint.
- Cancellation is cooperative. Network downloads can stop mid-stream. Game discovery and synchronous file checks finish before the next cancellation checkpoint. A committed change requires rollback. The UI offers the previous distinct configuration. Repeating Apply on an unchanged manifest refreshes discovery without replacing the rollback point. Apply checks the installed version, installation directory and executable path against the server catalog before replacing files. Discovery checks the target installation before launching Factorio and again before publishing results. Deletion removes references, and uninstalled games go to quarantine. Old objects and transaction directories remain in this disposable lab for diagnosis. Automatic storage reclamation is outside this rehearsal.
- Version removal journals the version, transaction ID, revision and installation digest before moving the game to quarantine. Startup restores an uncommitted removal and preserves a committed one. Conflicting evidence stops recovery. For older labs with a missing managed directory and no journal, startup drops the stale inventory entry so you can reinstall from cache. Missing versions used by an installed game or rollback point require manual recovery.
- The mod editor handles declared Boolean, integer, double and string values. Unknown types and complex values remain read-only. Runtime-global and per-user edits affect the file defaults. This tool does not modify live players or values already stored in a world. Typed changes require discovery of the installed set. Raw settings replacement accepts bounded 2.x property trees.
- This branch targets the M5 behavior behind 71 Go inventory entries. Its API groups aliases into explicit commands. The Go paths, M2 account sessions, VPN dispatch, M4 server setup wizard and live rollout are separate integration work. No dashboard PR is required to exercise M5.

## API

Use the URL fragment as the `X-Workshop` header. All mutations use POST. Calls return JSON except ZIP downloads and fixed diagnostics. Supply an explicit server ID. Use the current revision from the server view for edits.

| Route | Purpose |
| --- | --- |
| GET `/api/servers`, `/api/servers/{id}` | IDs, installed and desired sets, preview issues and changes, library, versions, packs, saves and portal status |
| GET `/api/summary/{id}` | Filtered enabled names and versions. An administrator can issue a per-server `viewer_token` and invalidate it with `revoke_viewer`. Viewers have no other privileges. |
| POST `/api/command` | JSON such as `{"server":"1","revision":0,"action":"pin","name":"example","version":"1.0.0"}` |
| POST `/api/upload/{id}/{revision}/{kind}` | Raw bytes. Kind is `mod`, `settings` or a three-part game version. |
| GET `/api/export/server/{id}`, `/api/export/pack/{name}` | Export a ZIP with exact artifacts and settings |
| GET `/share/{key}` | Explicit, revocable local pack capability |
| WS `/ws`, POST `/api/cancel` | Administrator token as WebSocket subprotocol. Latest progress snapshot for the one active job, including server and bytes. Reconnect and reread server state after a disconnect. |

| Commands | Arguments |
| --- | --- |
| `reset`, `manifest`, `clear`, `pin`, `toggle`, `remove`, `resolve`, `apply`, `rollback` | Full `manifest` like the returned desired object, or `name` and `version` for pin/update, Boolean `value` for toggle |
| `channels`, `download_game`, `install`, `select_version`, `uninstall`, `clear_download` | Exact `version`, plus `channel` for selection |
| `portal`, `login`, `password_login`, `logout` | Optional exact `name` or `page` for browsing. Login uses username in `name` and token or password in `value`. Credentials remain in process memory. |
| `portal_import`, `portal_pin`, `portal_batch`, `sync_dependencies`, `delete_asset` | Name and exact version, a name-to-version map in `value` for batch, library key in `name` for deletion |
| `save_pack`, `save_preset`, `load_pack`, `load_preset`, `delete_pack`, `delete_preset`, `share`, `revoke` | Collection `name`. Save accepts an optional complete `manifest`. |
| `save`, `sync_save`, `settings`, `setting` | Save filename in `name`. For one setting supply declared `scope`, `name` and typed `value`. |

See the Factorio [portal API](https://wiki.factorio.com/Mod_portal_API), [download formats](https://wiki.factorio.com/Download_API), [settings layout](https://wiki.factorio.com/Mod_settings_file_format) and [property tree](https://wiki.factorio.com/Property_tree).

## Verification

Run the [native suite](README.md#verification), then `python tests/workshop.py`. For browser coverage, build the embedded manager as above and run `python tests/workshop_browser.py` with Playwright, Chromium and WebKit. Automated tests require no portal login.

For trusted local Factorio 2.1.28 copies, run `python tests/workshop_lab.py <installation> <vanilla-instance> <modded-instance>`. Use matching saves and installed ZIPs with at least one editable Boolean startup setting. The lab exercises a vanilla-only deployment, save-based reconstruction, settings, rollback, catalog isolation and a 60-tick benchmark per world. It never starts a multiplayer server.

## Dashboard Portal staging

On the server PC, use the loopback dashboard as the primary owner. An imported installation without an owner accepts its local administrators. Under **Mods → Mod Portal · Explore & updates**, enter an exact mod ID or browse the first page. **Check updates** sends installed community mod names to the [Factorio Mod Portal](https://wiki.factorio.com/Mod_portal_API) and compares releases for the pinned game series. Remote sessions cannot use this endpoint.

**Stage release** displays a trust prompt. Enter the Factorio username and Portal token only for an intended download. The manager passes credentials to Factorio over HTTPS and does not store them in the manifest. It checks the published checksum, ZIP layout, package ID and version before caching the archive in the private host directory. These checks do not establish trust in mod code. Keep the host’s `portal-cache` alongside its other installation files when moving a host.

After downloading, enable the new package or choose its version on the draft. Resolve dependencies before confirming. The selected version is copied into the child during creation. Existing games retain their original files. Use only trusted mods.
