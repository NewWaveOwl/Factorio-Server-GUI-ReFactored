# M3.1–M3.7 · Isolated Factorio runtime

The M7 executable exposes the same isolated runtime as the opt-in example. Replace `cargo run --locked -p server-runtime --example runtime_lab --` below with `refactored runtime` when using the package. Both entry points require a new working directory. The dashboard has no command channel to this console. Existing games and the production catalog remain separate.

## Reproduce the checks

Run from `rust/` on Windows or Linux. The automated tests use the scripted example and a loopback RCON stand-in. They require no game or credentials.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked --all-features
cargo build --locked --workspace --bins --examples
python tests/compatibility.py
```

### Real game rehearsal

Use a **trusted, disposable installation** of Factorio 2.1.28 containing `bin/x64`, `data` and the version's original settings template. Supply one or two separate mod directories, each with an explicit `mod-list.json` and matching startup settings. The game and mods execute locally. Keep the install, working directory, logs and generated credentials private. Factorio receives a per-launch RCON secret on its command line, which privileged local tools may see.

```sh
cargo run --locked -p server-runtime --example runtime_lab -- --trust-game INSTALL NEW_ROOT 8192 VANILLA_MODS MODDED_MODS
```

The root must be new. Each instance gets a separate configuration, copy of the selected mods, fresh world and randomly assigned loopback ports. The example checks RCON readiness, saves the first world, shuts down its server, checks the peer, then reloads both published saves and waits for confirmed exits. Omit the last argument for one game. On non-Windows platforms pass 0 to inherit limits. Only Windows x64 has been rehearsed with the actual game.

### Local administrator session

For interactive testing, use the same trusted inputs and a new root. Only the local operator should have access to stdin and stdout. This mode adds no network listener. Use `--control -` for defaults or supply a JSON policy file.

```sh
cargo run --locked -p server-runtime --example runtime_lab -- --trust-game --control controls.json INSTALL NEW_ROOT 8192 VANILLA_MODS MODDED_MODS
```

Example `controls.json` for two games

```json
{
  "one": {"autostart": true, "watchdog_seconds": 5, "save": "World.zip"},
  "two": {"autostart": false, "watchdog_seconds": 0, "save": "Load Latest"}
}
```

Autostart runs once after registration. By default, autostart and health checks are off and the selection is `Load Latest`. Set a watchdog interval of 1 to 86400 seconds to retry authenticated RCON probes. If the first readiness response is lost, the game stays in `Starting` under its original owner. The watchdog retries readiness on its next tick. With probes off, retry `start` or request a safe stop. Each retry allows up to five seconds to authenticate and confirm the original world. The runtime keeps the same process and selected save throughout recovery. The watchdog never kills, restarts or publishes a world.

Try these commands one line at a time. Omit commands for `two` when using one game.

```text
one status
two select Load Latest
all start
one /players online count
two follow
all save
unfollow
one restart
two logs
all stop
exit
```

- Select an existing ZIP by filename or use `Load Latest` while stopped. `Load Latest` selects the newest modification time, breaking ties by ascending UTF-8 filename as in Go. Each start batch resolves choices within the respective saves directories before launching. Restart uses the running world. Selections are local to this session.
- Use `one`, `two` or `all` for start, save, restart and stop. Each result is independent. Busy games reject conflicting operations. Exit, end of input, invalid UTF-8 and failed terminal writes trigger a safe stop of each game. A failed live log write also wakes the operator loop while input is idle. Shutdown waits for each watchdog probe independently. If a report fails, cleanup continues for the remaining games. If a stop fails, `exit` keeps the session open. If input is already closed, inspect any unresolved children manually.
- Target a single game for `/players`, `/players online`, `/players online count`, `/time`, `/evolution`, `/seed` or `/shout MESSAGE`. RCON may return no text. Both `/save` and `/server-save` go through validated publication. Raw quit, load, script, multiline and named save commands are blocked.
- `logs` shows up to 25 recent lines. `follow` starts with up to 10 lines and closes on a new world or exit. Subscribe again after restart. A slow reader sees a gap count when the 256-line buffer rolls over. Filters redact known launch secrets, common credential labels, path separators, control characters and lines over 2048 bytes. Treat all output as private because arbitrary mod or player text may contain other sensitive information.

## Review guide

| Step | Behavior | Evidence |
| --- | --- | --- |
| M3.1 | Reject duplicate starts, recycled instance IDs, stale generations and expired attempts. | 100 scripted cycles, a simulated 90-second deadline, peer isolation and crash tests. |
| M3.2 | A single mutable owner holds the child handle. An exclusive marker records the launch ID, PID and phases. A failed launch releases its reservation when no child remains. Uncertain ownership retains the marker until a confirmed exit or manual reconciliation. | Temporary generator and game processes, duplicate-start refusal, real restart from a published save. |
| M3.3 | Bind game and RCON to loopback. Use fresh authenticated connections and bounded frames, request IDs and deadlines for player queries, save and quit. | Authentication failure, unrelated replies, malformed frames and disconnect tests. World changes during startup, polling or player queries invalidate readiness and block further commands. |
| M3.4 | Every save uses a unique same-volume staging directory. Require matching manual start, engine completion and RCON acknowledgement. Check the connection, file identities, child and queued engine events immediately before atomic replacement. A new world load invalidates this generation, including retries. Authorize quit only after publication. | Both arrival orders, ambiguous output, CRC corruption, empty or truncated data, connection loss before replacement and a locked Windows destination. |
| M3.5 | For 64-bit Windows, bind the suspended generator or server to its own Job Object, verify membership and the configured process cap, then resume it. Sample working set and private bytes from the process handle. | Real 6144 and 8192 MiB runs plus a 512 MiB fixture beside an uncapped fixture. Zero inherits host policy. Other nonzero values must be 512–1048576 MiB. Unsupported platforms reject caps and leave memory counters unavailable. |
| M3.6 | Per-game autostart, optional RCON watchdog and independent bulk actions. | Tied save timestamps, duplicate requests, startup recovery on the original PID, partial stop failure, reauthentication and peer isolation tests. |
| M3.7 | Local command allowlist and bounded per-generation log streams. | Invalid input, disconnected output pipes with two games, safe shutdown during a probe, save validation, command rejection, redaction, gap reporting, reload and restart isolation tests. |

The offline inspector keeps its legacy ZIP compatibility rules. Publication uses stricter [split-level checks](../save-archive/src/lib.rs) with one root, contiguous numbered segments, ZIP CRC reads and one complete zlib stream per numbered segment. The total inflated size must equal the unsigned little-endian byte count in the eight-byte metadata entry. Truncated trailers, extra streams and mismatched sizes block publication even when the ZIP CRCs pass. Limits are 65,536 entries, 512 MiB of level entries, 512 MiB of inflated segment data and 512 MiB of other files. ZIP integrity cannot prove a world is playable. The example reopens the result with the same game and mods.

## Failure and integration boundaries

A failed save leaves the running process under its owner and preserves unconfirmed `.fsm-save-*` files for review. A timeout never escalates to a kill. After a lost handle, an interrupted run or an unconfirmed quit, inspect the marker, process identity, ports and copies manually. A PID alone cannot prove ownership. Do not retry on the same root or delete it while a process may still be using it. An interrupted example can leave a game running.

This is a single-owner lab. Fleet registration rejects an existing `.runtime-owner` marker. If a marker appears later without a matching child handle, status becomes `Unknown` and shutdown reports the conflict. Durable operation replay after manager restart, authenticated dispatch from the dashboard, imported instance binding, Linux-specific shutdown and custom launchers still require integration. For rollback, confirm the test processes exited and revert the runtime changes. No production data conversion is involved.
