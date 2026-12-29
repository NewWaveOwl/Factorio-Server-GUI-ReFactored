# M6.0–M6.5 · Read-only telemetry lab

The optional exporter and viewer are for disposable copies. No launch, mod install or sharing policy changes occur when the manager starts. The dashboard can run without any telemetry source.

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

Open the printed loopback address and choose **Open viewer**. Visit **Player map**, **Research** and **Production**. Switch to the other instance and sign in again to check isolation. Stop the writer to see readings expire. A rate needs two comparable samples. The dashboard never uses the static design preview as a fallback.

## Bind a copied game

1. Preserve an untouched copy. Use a separate Factorio 2.1 installation, private write directory, cloned save, matching mod settings and loopback-only ports. Disable public and LAN visibility. Enable updates while no players are connected if testing headless.
2. Explicitly copy [fsm-telemetry_0.1.0](factorio-mod/fsm-telemetry_0.1.0) into the **test** mod directory and enable it in the test mod list. The mod reads game data and writes `script-output/fsm-telemetry.json` on the server. It has no command channel. Treat this directory as private because it contains names and physical positions.
3. Use the dashboard command above with the game's existing `script-output` directory in place of the sample directory. Repeat `--telemetry INSTANCE GENERATION SCRIPT_OUTPUT` for additional games. Place these arguments after optional `--feed DIRECTORY` and before `--https`. Unknown instance IDs and repeated IDs or physical directories fail startup.
4. Choose a positive, increasing generation **for each game launch, world replacement or restore**. Stop and rebind the viewer on a handoff. The map seed is a label and can repeat. The operator-supplied instance and generation distinguish copies with identical seeds. A manager-only restart may reuse the generation. The reader waits for a new write after binding and rejects old generations and replayed sequences.
5. To detach, restart the viewer without that binding. This leaves the bounded counter history in the private dashboard database. To roll back the game use the preserved copy and original mod set. Do not rely on removing the exporter from an arbitrary save.

## Contract and limits

| Step | Implementation and review criteria |
| --- | --- |
| M6.0 | Compare matching game copies, record limitations and confirm that missing data stays unavailable. |
| M6.1 | Lua emits a complete newline-terminated schema 1 document every 120 game ticks. Research, chart and flow samples refresh every 600 ticks. A failed statistics scan remains unavailable until the next scheduled scan. Sleeping or paused worlds produce no new game ticks. |
| M6.2 | The Rust worker polls local sources once per second. It rejects incomplete, oversized, malformed and expired frames. Only an authorized instance snapshot or WebSocket heartbeat carries the validated report. The manager sends `status.sampled_ms` and the report's `remaining_ms` at that instant. The viewer measures elapsed time from the start of the authenticated snapshot request using its monotonic clock. This charges delivery time against the six seconds from the source file's modification time, even if the browser and manager clocks differ. Request latency can cause slightly early expiry. Older snapshots cannot replace newer readings, and repeated heartbeats never restart the timer. Process health stays independent. |
| M6.3 | Markers use each connected player's physical surface, force and coordinates. A 17 × 17 grid samples generated, charted tiles at eight-tile intervals around the first local player or spawn. Unknown cells stay blank. Players outside the grid retain coordinates. This coarse grid does not show entities or reveal uncharted terrain. |
| M6.4 | Show current technology, level, progress, science pack IDs, amounts and queue by force. Only the active queue slot is omitted. Repeated levels of the same technology remain in order. Idle forces show no active research. |
| M6.5 | Show separate production and consumption per game minute by force, surface, item or fluid and prototype ID. Rates are counter deltas multiplied by 3,600 and divided by elapsed ticks. A counter decline, new series or gap over one game minute yields a missing interval. Inventory, remaining ore, icon resolution and quality breakdowns are outside this lab. |

The maximum frame size is 256 KiB. Limits include 256 players, 32 force/surface pairs, 1,024 flow rows, 256 queued technologies and 128 packs per research project. Unsupported frames produce an unavailable report. The source must be a trusted local directory with a single writer. A mod with write access can falsify its own data. Only share a server when all of its viewers may see all exported forces and positions.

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

Headless trials had no connected players or charted terrain. Player travel, respawn and terrain alignment need a real client. The browser and geometry tests use synthetic positions and terrain. Also verify matching and mismatched client mod sets, achievements, in-game rate parity and a large active world before any production use. Treat exporter saves as modded and use matching test clients until verified.

Run `lua5.4 tests/exporter.lua` from `rust/` for queue and failed-scan regression tests with a simulated game API. Run `cargo test --locked -p telemetry` for input and history tests. After rebuilding the UI and dashboard, run `python tests/dashboard.py Dashboard.test_telemetry Dashboard.test_telemetry_expiry` for the live reports and interrupted-heartbeat tests. The full test commands and build prerequisites are in [DASHBOARD.md](DASHBOARD.md).
