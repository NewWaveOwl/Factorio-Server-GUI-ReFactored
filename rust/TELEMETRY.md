# M6.0–M6.10 · Read-only telemetry lab

The dashboard can run without any telemetry source. The optional live exporter below is for disposable copies.

## Saved reports

Run `refactored dashboard host HOST 18476 3600 --trust-game --save-reports` for a loopback rehearsal. The host uses the verified published world on startup, then follows confirmed blocking rotation saves from the current game, manual saves, backups and the last-player save. It never chooses a rotation by timestamp or promotes one to the playable world. Keep last-player saving enabled for a current paused report.

The reader checks installation inputs, copies the save, verifies its digest and archive, and loads it in a private one-tick Factorio 2.1 benchmark. An offline Lua reader samples during initialization before the tick advances. Only the disposable copy of the mod list changes. Players install nothing. The benchmark has no multiplayer listener. The host discards a reading if its source changed. Refresh takes a game load and failed reads retry automatically.

Viewers see the save age and tick, cumulative production and consumption, research and charted terrain around spawn. Up to four areas can include a 136 × 136 tile view with machinery, logistics and power. Saved data has no live rates, player names or positions and stays available while paused. Live heartbeats still expire separately.

Budget for one additional offline process (up to 2048 MiB with the Windows memory limit) and a working copy of the mods and save in a private `.save-reader-*` directory under HOST. After an interrupted shutdown, inspect any such directories for an active process or ownership marker before cleaning them up. Keep these copies private and out of backups.

## Try the viewer without a game

Build the [embedded dashboard](DASHBOARD.md) from `rust/`. Use new paths. Keep the state directory private. To create test data, run these commands in one terminal.

```sh
python tests/fixtures.py target/sample-source
target/debug/refactored import --source target/sample-source --destination target/sample-lab
target/debug/refactored dashboard import target/sample-lab target/sample-state
python tests/telemetry.py target/sample-stream
```

The last command writes **synthetic data** every two seconds for up to an hour. In another terminal, replace INSTANCE with the first ID from the dashboard import.

```sh
target/debug/refactored dashboard serve target/sample-state 0 --telemetry INSTANCE 1 target/sample-stream
```

Open the printed loopback address and choose **Open viewer**. Visit **Player map**, **Research**, **Resources** and **Production**. Switch to the other instance and sign in again to check isolation. Stop the writer to see readings expire. A rate needs two comparable samples. The dashboard never uses the static design preview as a fallback.

## Bind a copied game

1. Preserve an untouched copy. Use a separate Factorio 2.1 installation, private write directory, cloned save, matching mod settings and loopback-only ports. Disable public and LAN visibility. Enable updates while no players are connected if testing headless.
2. Explicitly copy [fsm-telemetry_0.2.0](factorio-mod/fsm-telemetry_0.2.0) into the **test** mod directory and enable it in the test mod list. Use only one exporter version. A 0.1.0 frame can still supply the original reports, with missing quantities marked unavailable and neutral icons. Use the updated dashboard before enabling 0.2.0 because earlier readers reject the new fields. The mod reads game data and writes `script-output/fsm-telemetry.json` on the server. It has no command channel. Treat this directory as private because it contains names and physical positions.
3. Use the dashboard command above with the game's existing `script-output` directory in place of the sample directory. Repeat `--telemetry INSTANCE GENERATION SCRIPT_OUTPUT` for additional games. Place these arguments after optional `--feed DIRECTORY` and before `--https`. Unknown instance IDs and repeated IDs or physical directories fail startup.
4. Choose a positive, increasing generation **for each game launch, world replacement or restore**. Stop and rebind the viewer on a handoff. The map seed is a label and can repeat. The operator-supplied instance and generation distinguish copies with identical seeds. A manager-only restart may reuse the generation. The reader waits for a new write after binding and rejects old generations and replayed sequences.
5. To detach, restart the viewer without that binding. This leaves the bounded counter history in the private dashboard database. To roll back the game use the preserved copy and original mod set. Do not rely on removing the exporter from an arbitrary save.

## Follow an M3 runtime automatically

This alternative to `--telemetry` pairs a dashboard instance with one local M3 working directory. Use trusted, disposable copies. Prepare a test mod directory with the exporter enabled as described above. No component installs it or alters the original game.

1. Import a dashboard state and copy its opaque instance ID. Build the runtime with `cargo build --locked -p server-runtime --example runtime_lab`. Create a private `control.json` with the actual dashboard ID in place of `INSTANCE`.

```json
{"one":{"autostart":true,"dashboard_instance":"INSTANCE"}}
```

2. Run the supervisor in one terminal. It generates a new isolated world. Once the control prompt appears, run the dashboard in a second terminal.

```sh
target/debug/examples/runtime_lab --trust-game --control control.json INSTALL NEW_ROOT 0 TEST_MODS
target/debug/refactored dashboard serve STATE 0 --runtime INSTANCE NEW_ROOT/one
```

3. Try `one restart`, `one stop`, `one start` and `exit` at the supervisor prompt. A paused world may report running with no game statistics. M3 uses auto-pause by default. The dashboard can observe a child without the exporter. The optional second game uses its own ID and `NEW_ROOT/two`.

The local control loop publishes a private heartbeat in the working directory, outside `script-output`. Keep the entire root private and writable only by its owner. The dashboard checks the instance ID, root identity, heartbeat age and active lease before accepting a game frame. It waits for a fresh write after observing a launch. Each new lease starts a new SQLite generation, even if the seed and tick repeat. A manager-only restart can resume the same lease. During a blocking operation the heartbeat may expire. An unavailable heartbeat shows stale status and hides telemetry. A manual Go preview feed cannot override an M3 binding.

## Private icons

Use an offline snapshot containing the same game, startup settings and enabled mods as the test world, including the exporter. Run M1 discovery against `LAB/ready/snapshot` first. Import into a fresh state with `target/debug/refactored dashboard import LAB STATE --cache CACHE --icons`. This is opt-in and does not run the game.

The importer checks the M1 fingerprint, then resolves prototype PNGs in the installed data and enabled unpacked or zipped mods. It retains at most 4,096 IDs and a roughly 4 MiB encoded pixel budget per instance. The 24 × 24 tiles use the first icon layer and the left square of sprite strips. Tints and layer composition are outside this preview. Missing graphics, unsupported artwork and mismatched active mod versions use neutral markers. Snapshot import must be repeated after a configuration change, including changed startup settings or changed files with the same version. Cache files are private operator data. Exclude them from distributions and shared exports.

Only authenticated loopback sessions can request these tiles. VPN sessions receive no icon index. The browser sends an instance and a numeric index, never a prototype path. No game graphics are bundled. [Dashboard upgrade and restore](RELEASE.md#upgrade-and-restore) preserve the private caches for registered instances. Keep them with the private state backup.

## Contract and limits

| Step | Implementation and review criteria |
| --- | --- |
| M6.0 | Compare matching game copies, record limitations and confirm that missing data stays unavailable. |
| M6.1 | Lua emits a complete newline-terminated schema 1 document every 120 game ticks. Research, chart and flow samples refresh every 600 ticks and when a player first needs a force/surface pair missing from a successful sample. A failed statistics scan remains unavailable until the next scheduled scan. Sleeping or paused worlds produce no new game ticks. |
| M6.2 | The Rust worker polls local sources once per second. It rejects incomplete, oversized, malformed and expired frames. Only an authorized instance snapshot or WebSocket heartbeat carries the validated report. The manager sends `status.sampled_ms` and the report's `remaining_ms` at that instant. The viewer measures elapsed time from the start of the authenticated snapshot request using its monotonic clock. This charges delivery time against the six seconds from the source file's modification time, even if the browser and manager clocks differ. Request latency can cause slightly early expiry. Older snapshots cannot replace newer readings, and repeated heartbeats never restart the timer. Process health stays independent. |
| M6.3 | Markers use each connected player's physical surface, force and coordinates. A 17 × 17 grid samples generated, charted tiles at eight-tile intervals around the first local player or spawn. Unknown cells stay blank. Players outside the grid retain coordinates. This coarse grid does not show entities or reveal uncharted terrain. |
| M6.4 | Show current technology, level, progress, science pack IDs, amounts and queue by force. Only the active queue slot is omitted. Repeated levels of the same technology remain in order. Idle forces show no active research. |
| M6.5 | Show separate production and consumption per game minute by force, surface, item or fluid and prototype ID. Rates are counter deltas multiplied by 3,600 and divided by elapsed ticks. A counter decline, new series or gap over one game minute yields a missing interval. Flow counters do not distinguish quality. |
| M6.6 | Show logistic network item counts by force, surface and quality and generated resource amounts once per surface. These measurements do not include non-network storage or fluid tanks. A missing measurement is unavailable. Empty measurements show no recorded entries. |
| M6.7 | Resolve local icons for research, science packs, items, fluids and resources using the verified per-instance catalog. |
| M6.8 | Pair the read-only dashboard with the M3 fleet. Follow fresh launches and confirmed exits automatically. Runtime status retains the sample timestamp even when stale. Player totals derived from telemetry expire with the reading. Independent process metrics retain their own lifetimes. |
| M6.9 | [Multiplayer trial](tests/m6/README.md) with a real graphical client and same-tick checks during travel and respawn. |
| M6.10 | [Active-world trial](tests/m6/README.md) with timed updates, server file writes and retention checks. |

Resource amounts include uncharted deposits on generated terrain. Only share with viewers entitled to those totals. Infinite deposits report engine amounts, which cannot predict lifetime yield. The exporter limits a stock measurement to 128 networks and 4,096 input rows. It admits up to 512 combined resource rows and discards optional measurements first if they push the frame over budget.

The 256 KiB frame limit includes the final newline. At most 262,143 bytes of JSON fit. Limits include 256 players, 32 force/surface pairs, 1,024 flow rows, 256 queued technologies and 128 packs per research project. Unsupported frames produce an unavailable report. The source must be a trusted local directory with a single writer. A mod with write access can falsify its own data. Only share a server when all of its viewers may see all exported forces and positions.

SQLite stores a per-instance watermark and flow counters in `telemetry_head` and `telemetry_points`. Names of players and coordinates stay out of history. Every counter pair carries the tick at which its continuous series began. The viewer leaves a gap across a reset even after the reset sample is removed. Legacy rows without continuity metadata can seed new intervals, but older unverifiable rates display as unavailable. Keep the last cumulative sample of each ten-second bucket for two game minutes and each minute bucket up to ten game minutes. A changed generation, world label or accepted tick rewind starts a fresh history. The client plots each interval at its tick width.

## Evidence and remaining checks

Windows x64 Factorio 2.1.28 build 88205. One benchmark per configuration, 3,600 updates on the same copied ZIP, with other development activity on the host. These short runs are noisy and exclude server file I/O. They do not establish a performance budget.

| Copy | ZIP bytes | Baseline ms/update | With exporter ms/update |
| --- | ---: | ---: | ---: |
| Base only | 439,193 | 0.319 | 0.435 |
| Base plus 30 mods | 1,296,803 | 0.460 | 0.500 |

The modded trial included Space Exploration 0.7.64 and Krastorio 2 2.1.4. See the [trial manifest](tests/telemetry-mods.txt). To repeat the benchmark, supply trusted **copies** and a new destination. The harness copies inputs into that destination, enables the exporter only for its second benchmark and retains local logs.

```sh
python tests/telemetry_lab.py INSTALL SAVE_ZIP MODS NEW_DESTINATION --ticks 3600
```

Separate loopback server trials produced valid base and modded snapshots. The modded frame included `nauvis` and `aai-signals`. A disposable test-only producer activated Logistics and added known flows to the base copy. At statistics tick 1,800, 29 injections of 10 plates produced, 4 consumed and 20 water produced gave the expected 290, 116 and 580. Real frames passed through the dashboard. The modded save written with the exporter reopened without it for 1,200 benchmark updates. No game assets or save files are distributed.

The first headless trials had no connected players. See the [multiplayer and performance evidence](tests/m6/README.md) for the follow-up trials. Use matching mods on clients and the server. Enabling the exporter makes the session modded. [Factorio tracks modded achievements separately](https://wiki.factorio.com/Achievements) and they do not register with Steam.

Additional Windows Factorio 2.1.28 benchmark copies produced six snapshots each over 720 updates. The base-content fixture reported five resource types on Nauvis and the 30-mod fixture reported seven. A test-only provider chest containing 47 iron plates produced 47 normal-quality plates. The reduced benchmark installation lacks the full graphics tree. Icon tests use generated PNGs in synthetic base and mod files. The automatic handoff test uses M3 with a scripted engine.

Run `lua5.4 tests/exporter.lua` from `rust/` for the queue, failed-scan and frame-size regression tests with a simulated game API. Run `cargo test --locked -p telemetry` for input and history tests. After rebuilding the UI and dashboard, run `python tests/dashboard.py Dashboard.test_telemetry Dashboard.test_telemetry_expiry Dashboard.test_telemetry_delivery Dashboard.test_telemetry_refresh Dashboard.test_private_icons Dashboard.test_runtime_handoff Dashboard.test_runtime_browser` for the live reports and interrupted-heartbeat tests. The full test commands and build prerequisites are in [DASHBOARD.md](DASHBOARD.md).
