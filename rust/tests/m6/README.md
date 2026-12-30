# M6 acceptance trials

Run from `rust/`. The two Lua files here **change gameplay**. Use one at a time, only on trusted disposable copies. Keep game data, player profiles, mods, saves, logs and captured frames private. Neither fixture belongs in the distributed mod. Use a fresh write directory with an empty `saves/` and `script-output/`, private loopback binding, LAN and public listing disabled, a random password, autosave off and auto-pause off. Keep the original save separately.

For each fixture create a local `mods/zzz-fsm-trial_0.1.0/` directory, copy the chosen Lua file there as `control.lua` and use this `info.json`. Enable it explicitly in the disposable mod list. The optional dependency lets the exporter sample before the test records its reference values.

```json
{
  "name": "zzz-fsm-trial", "version": "0.1.0", "title": "Offline acceptance test",
  "author": "lab", "factorio_version": "2.1", "dependencies": ["base", "? fsm-telemetry"]
}
```

## M6.9 · Multiplayer

1. Start a fresh base world with `journey.lua` and the shipped exporter. Bind the [dashboard](../../TELEMETRY.md) to its script output. Use an isolated client profile without Steam credentials. Try joining without the exporter, then with the identical server mod set. Keep the fixture installed on both. Use one matching client and one join per world.
2. Start capture before the matching join. Leave the client connected through death and respawn. The fixture sets up Logistics, injects known item and fluid flows and moves the character to a new surface just after a scheduled statistics tick. It reads independent production counters, physical position, terrain, ore and research from the game. The fixture logs the teleport tick independently. The checker saves all player heartbeats and requires the first 120-tick boundary after the teleport to contain fresh statistics and a matching player, force and destination area. A later sample cannot replace that heartbeat. Older captures without the travel event and intermediate frames must be repeated. The checker also requires a charted sample for each stage and compares the physical location with the central cell. Keep captured files private.
3. Check the viewer's marker and terrain during each stage. Exit the client normally and inspect the private profile for separate achievement storage. Check the server log for desyncs and verify the client has no exporter output.

```sh
python tests/m6/check_journey.py SERVER/factorio-current.log NEW_FRAMES --capture SERVER/script-output --seconds 150
python tests/m6/check_journey.py SERVER/factorio-current.log NEW_FRAMES
```

### Observations

Factorio 2.1.28 build 88205, Windows x64, standalone graphical client, private dedicated server and Chromium. The server rejected the client missing only the exporter with `ModsMismatch`. The matching client joined. The client created `achievements-modded.dat`. [Factorio's achievement rules](https://wiki.factorio.com/Achievements) apply to all mods. No Steam account or unlock was tested.

In the first trial seven scheduled frames matched the game. The viewer showed Nauvis at (0, 0), then m6-lab at (−16, 32), then (0, 0) after respawn. At ticks 3,600 and 4,200 on m6-lab, plate counters went from 140 to 240 made and 56 to 96 consumed. Water rose from 280 to 480. Over those 600 ticks the rates were 600, 240 and 1,200 per game minute. Both frames reported Logistics and 503,171 iron ore.

The original cache could emit a player with no matching area between scheduled samples when a surface was created during travel. After the fix, the first heartbeat on the new surface at tick 3,720 already had the corresponding area and a fresh statistics tick. Seven scheduled frames passed the checker again. Chromium showed the marker on the correct surface after travel and respawn. No desync was logged and the client wrote no telemetry. Refresh both copies of the lab exporter from the same revision, even if both display 0.2.0.

A fresh capture with independent travel logging recorded the teleport at tick 3,060. The required tick 3,120 had matching statistics and a player area on m6-lab. The checker verified eight scheduled samples across the three stages. Replaying copies with that first heartbeat missing, unavailable, stale, assigned to the wrong area or replaced by the next heartbeat failed in each case.

## M6.10 · Active world

1. Start with a copy of the [SE and K2 pack](../telemetry-mods.txt) and `factory.lua` without the exporter. The fixture generates terrain, charts it, powers rows of inserters and requests a server save called `Fixture` once over 10,000 are working. Wait for save completion and stop the server. Keep this fixture mod in both runs so generation is skipped on reload and its activity checks continue.
2. Run the command below with a new destination. It benchmarks the same ZIP sequentially, baseline first. Each phase discards 3,600 updates and measures 108,000 more (30 game minutes at 60 UPS). It reads `wholeUpdate` in nanoseconds from the engine's verbose tick table, requires sequential rows, writes `summary.json` and compares integer nanoseconds for the nearest-rank p95. Exactly 5% overhead passes. Keep the host otherwise idle.
3. Separately launch private dedicated servers from those same bytes with and without the exporter. Bind distinct manager instances to their empty output folders. After warm-up, record new frames for 30 minutes. Check 120-tick sequence continuity, the absence of baseline output and the manager's `telemetry_head` and `telemetry_points` for each instance. The manager may trail the latest write by a poll. A travel sample between scheduled ticks shares the next 600-tick bucket so the previous scheduled point survives for the minute rollup. Every retained tick must be within 36,000 ticks of the latest accepted statistics sample. Expect at most 13 recent samples plus nine older minute buckets. Compare manager resource use separately from game update timings.

```sh
python tests/telemetry_lab.py INSTALL Fixture.zip MODS NEW_DESTINATION --warmup 3600 --ticks 108000 --enforce
python tests/telemetry_checks.py
cargo test --locked -p telemetry
```

### Engine measurements

Windows x64, Ryzen 5 5600X, 32 GiB RAM, Factorio 2.1.28 build 88205, Space Exploration 0.7.64 and Krastorio 2 2.1.4. The generated ZIP was 5,840,300 bytes with 6,142 chunks at setup and 12,215 working inserters at save time. This is a repeatable synthetic workload. A single host and mod pack cannot establish performance across all operators' factories. The separate 24-hour manager resource trial remains a release check.

Both configurations still reported 11,924 working inserters at ticks 36,000, 72,000 and 108,000. The sequential engine benchmark produced these whole-update timings.

| Exporter | Measured updates | Median | p95 | p99 | Maximum |
| --- | ---: | ---: | ---: | ---: | ---: |
| Off | 108,000 | 1.322 ms | 13.645 ms | 21.060 ms | 76.241 ms |
| On | 108,000 | 1.033 ms | 11.311 ms | 17.325 ms | 1,336.774 ms |

The observed p95 change was −17.11%, within the proposed +5% limit. This single ordered pair is sensitive to host variability and does not establish a speedup. The exporter run had a long outlier at measured log row `t16934`. The engine attributed 1,327.034 ms to `electricHeatFluidCircuitUpdate`. The cause is unresolved. Keep the tail latency caveat when evaluating another machine.

### Dedicated server I/O and retention

Two private server processes ran concurrently on the same host from byte-identical copies, with and without the exporter. They used separate write directories and two bindings in a disposable dashboard. The sequential benchmark above supplies the update timings. The dedicated run measures real output and retention under normal game pacing.

- After warm-up, 108,000 ticks from 5,400 to 113,400 took 1,800.31 seconds. The enabled server produced 900 consecutive new frames totaling 2,038,592 bytes. The disabled server produced no telemetry. Both reported 11,924 working inserters at all three activity checks.
- Sampling SQLite at each frame, the manager trailed the file by at most one heartbeat. An extra poll confirmed acceptance through tick 113,400. All 180 new statistics intervals were observed. Every history window stayed within 36,000 ticks and at most 22 rows. No adjacent retained points were more than 3,600 ticks apart.
- During the measured window the dashboard used 5.48 CPU seconds. Its peak sampled working set was 14,520,320 bytes and the sampled SQLite files peaked at 61,992 bytes. The game processes used 449.33 CPU seconds off and 439.16 on. These are observations from a small two-surface report without connected players, separate from the multiplayer trial.
