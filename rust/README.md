# Rust migration · Step 1

This first part of [M0 and M1](../docs/rust-migration.md#first-implementation-pr) checks an offline, sanitized snapshot. The CLI only supports inspection. It never starts Factorio, connects to RCON, installs mods or migrates data.

## Try a synthetic snapshot

Run from `rust/` with rustup and Python 3.13. The toolchain file pins Rust and the lockfile pins dependencies. Python is only used for test data and the black-box tests.

```sh
cargo build --locked --bins --examples
python tests/fixtures.py target/demo
cargo run --locked -- inspect --source target/demo --dry-run
```

Choose a new destination for every generation. The fixture generator refuses an existing directory. It creates two isolated instances, one vanilla and one with a synthetic mod, two saves, a placeholder binary, a shared SQLite database and fake secrets. The archives exercise structure and checksums only. They cannot be played.

A successful run reports two servers, two saves, one active user, two mod assets, one manifest and no blockers. The JSON uses one-based catalog row numbers. It omits credentials, paths, account names and raw errors. Exit codes are **0** for a clean inspection, **1** for blockers and **2** for incorrect arguments. On failure counts may be partial. Fix the reported issue on a separate copy and repeat.

## Snapshot contract

Use a stable copy with no writers. The first inspector expects paths rebased relative to the snapshot directory using forward slashes. It rejects absolute paths, traversal and links along inspected paths. Do not point it at a running installation. Automatic path conversion, legacy databases and migration writes are later steps.

- `conf.json` supplies `servers_root`, `fsm_data_dir` and `sq_lite_database_file`. The Go [version 1 catalog](../src/factorio/manager.go) lives under the server root in `servers.json`. Both JSON files are limited to 8 MiB each.
- Check duplicate IDs and game or RCON ports within each protocol. Validate instance roots, version directories, binary placeholders, settings, mods and saves against the Go layout. Require an existing selected save or a resolvable **Load Latest** selection when specified.
- Read top-level save ZIPs without extraction. Ignore recovery directories. Check for nonempty `level.dat` or `level-init.dat` entries and verify their checksums, with a combined 512 MiB uncompressed level limit per ZIP. A pass does not establish game loadability.
- Supply a standalone SQLite backup without WAL, SHM or journal sidecars. SQLx opens it read-only and immutable. Count active users, assets and manifests and check manifest references and artifact files. Bundled DLC may have an empty artifact path. Mod dependency discovery and full database validation remain future work.

## Verification

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --locked --bins --examples
python tests/compatibility.py
```

The Python suite compares snapshot contents and file modification times across clean and blocked runs. The `fake_factorio` Cargo example emits scripted save events over standard I/O. It lets tests control acknowledgment order, delay, failure and interruption without a live game. Process supervision and publication of recovery saves remain in M3.

This step leaves the Go application and its 133 routes unchanged. To roll back, stop using the inspector and revert the step's commit. No database rollback is needed.
