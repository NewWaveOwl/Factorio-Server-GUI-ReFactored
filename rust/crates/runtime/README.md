# M3.1–M3.5 · Isolated Factorio runtime

This library and opt-in example operate on newly created working directories. The manager CLI, browser, production catalog and existing games have no connection to this runtime.

## Reproduce the checks

Run from `rust/` on Windows or Linux. The automated tests use the scripted example and a loopback RCON stand-in. They require no game or credentials.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked --all-features
cargo build --locked --bins --examples
python tests/compatibility.py
```

### Real game rehearsal

Use a **trusted, disposable installation** of Factorio 2.1.28 containing `bin/x64`, `data` and the version's original settings template. Supply one or two separate mod directories, each with an explicit `mod-list.json` and matching startup settings. The game and mods execute locally. Keep the install, working directory, logs and generated credentials private. Factorio receives a per-launch RCON secret on its command line, which privileged local tools may see.

```sh
cargo run --locked -p server-runtime --example runtime_lab -- --trust-game INSTALL NEW_ROOT 8192 VANILLA_MODS MODDED_MODS
```

The root must be new. Each instance gets a separate configuration, copy of the selected mods, fresh world and randomly assigned loopback ports. The example checks RCON readiness, saves the first world, shuts down its server, checks the peer, then reloads both published saves and waits for confirmed exits. Omit the last argument for one game. On non-Windows platforms pass 0 to inherit limits. Only Windows x64 has been rehearsed with the actual game.

## Review guide

| Step | Behavior | Evidence |
| --- | --- | --- |
| M3.1 | Reject duplicate starts, recycled instance IDs, stale generations and expired attempts. | 100 scripted cycles, a simulated 90-second deadline, peer isolation and crash tests. |
| M3.2 | A single mutable owner holds the child handle. An exclusive marker records the launch ID, PID and phases. A failed launch releases its reservation when no child remains. Uncertain ownership retains the marker until a confirmed exit or manual reconciliation. | Temporary generator and game processes, duplicate-start refusal, real restart from a published save. |
| M3.3 | Bind game and RCON to loopback. Use fresh authenticated connections and bounded frames, request IDs and deadlines for player queries, save and quit. | Authentication failure, unrelated replies, malformed frames and disconnect tests. No general-purpose console API. |
| M3.4 | Every save uses a unique same-volume staging directory. Require matching manual start, engine completion and RCON acknowledgement. Check the connection, file identities, child and queued engine events immediately before atomic replacement. A new world load invalidates this generation, including retries. Authorize quit only after publication. | Both arrival orders, ambiguous output, CRC corruption, empty or truncated data, connection loss before replacement and a locked Windows destination. |
| M3.5 | For 64-bit Windows, bind the suspended generator or server to its own Job Object, verify membership and the configured process cap, then resume it. Sample working set and private bytes from the process handle. | Real 6144 and 8192 MiB runs plus a 512 MiB fixture beside an uncapped fixture. Zero inherits host policy. Other nonzero values must be 512–1048576 MiB. Unsupported platforms reject caps and leave memory counters unavailable. |

The offline inspector keeps its legacy ZIP compatibility rules. Publication uses stricter [split-level checks](../save-archive/src/lib.rs) with one root, contiguous numbered segments, ZIP CRC reads and one complete zlib stream per numbered segment. The total inflated size must equal the unsigned little-endian byte count in the eight-byte metadata entry. Truncated trailers, extra streams and mismatched sizes block publication even when the ZIP CRCs pass. Limits are 65,536 entries, 512 MiB of level entries, 512 MiB of inflated segment data and 512 MiB of other files. ZIP integrity cannot prove a world is playable. The example reopens the result with the same game and mods.

## Failure and integration boundaries

A failed save leaves the running process under its owner and preserves unconfirmed `.fsm-save-*` files for review. A timeout never escalates to a kill. After a lost handle, an interrupted run or an unconfirmed quit, inspect the marker, process identity, ports and copies manually. A PID alone cannot prove ownership. Do not retry on the same root or delete it while a process may still be using it. An interrupted example can leave a game running.

This is a single-owner lab. Durable operation replay after manager restart, authenticated dispatch from the dashboard, imported instance binding, Linux-specific shutdown and custom launchers still require integration. Autostart, watchdogs, bulk controls and the interactive console are outside this step. For rollback, confirm the test processes exited and revert the runtime changes. No production data conversion is involved.
