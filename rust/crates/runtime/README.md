# M3.1 · Simulated lifecycle

Run from `rust/` on Windows or Linux.

```sh
cargo test --locked -p refactored-runtime --features lab
```

Each lifecycle represents one confirmed stopped instance. Its owner serializes requests and holds the child handle. The lab adapter launches the existing scripted example through Cargo and waits for process exit. It runs 100 cycles and injects a save failure and an unexpected exit with two children. Pure tests advance the clock without sleeping.

## Integration boundary

- M1 supplies the stable instance identity and resolves physical ownership before creating a lifecycle. Keep a single owner per instance. In-memory generation tokens expire when that owner is replaced, even if a display ID is reused.
- M2 may display a viewer-safe projection of the current state. A running process alone says nothing about RCON readiness. Never send paths, process handles, log lines or operation tokens to viewers.
- M3 requires the same save attempt to receive a correlated manual save cycle and acknowledgement within 90 seconds. Only a confirmed process exit releases ownership. A failed save cancels the stop. Uncertain ownership blocks further starts.

The lab creates its own evidence under a controlled script. It does not validate real logs, RCON sessions, staged ZIPs or operating system process identity. Never feed unmatched lines into the state machine. Real adapters must verify all evidence and recovery publication before honoring a quit decision. Persistence across manager restarts, memory limits and live controls remain later work. This crate is disconnected from the manager executable.
