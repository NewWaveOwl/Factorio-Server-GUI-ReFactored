# Rust migration

For the combined M7 build, see [release packages and recovery](RELEASE.md) and the [route review](../docs/rust-release-routes.md).

See the [M5 workshop guide](WORKSHOP.md) for the embedded mod and Factorio version manager, its isolated lab, API and tests.

For the opt-in M2 server and browser build, follow the [embedded dashboard lab](DASHBOARD.md). The default build keeps the offline commands independent of WebAssembly.

For the isolated M4 workflow, see [backup, recovery and world management](WORLDS.md).

## Step 1 · Inspect an offline snapshot

This first part of [M0 and M1](../docs/rust-migration.md#first-implementation-pr) checks an offline, sanitized snapshot. The inspect command never starts Factorio, connects to RCON, installs mods or migrates data.

## Try a synthetic snapshot

Run from `rust/` with rustup and Python 3.13. The toolchain file pins Rust and the lockfile pins dependencies. Python is only used for test data and the black-box tests.

```sh
cargo build --locked --workspace --bins --examples
python tests/fixtures.py target/demo
cargo run --locked -- inspect --source target/demo --dry-run
```

Choose a new destination for every generation. The fixture generator refuses an existing directory. It creates two isolated instances, one vanilla and one with a synthetic mod, two saves, a placeholder binary, a shared SQLite database and fake secrets. The archives exercise structure and checksums only. They cannot be played.

A successful run reports two servers, two saves, one active user, two mod assets, one manifest and no blockers. The JSON uses one-based catalog row numbers. It omits credentials, paths, account names and raw errors. Exit codes are **0** for a clean inspection, **1** for blockers and **2** for incorrect arguments. On failure counts may be partial. Fix the reported issue on a separate copy and repeat.

## Snapshot contract

Use a stable copy with no writers. All commands expect paths rebased relative to the snapshot directory using forward slashes. Inspection rejects absolute paths, traversal and links along inspected paths. Do not point it at a running installation. Convert older LevelDB or single-server layouts on disposable copies first.

- `conf.json` supplies `servers_root`, `fsm_data_dir` and `sq_lite_database_file`. The Go [version 1 catalog](../src/factorio/manager.go) lives under the server root in `servers.json`. Both JSON files are limited to 8 MiB each.
- Check IDs, physical instance directories and game or RCON ports for conflicts. Distinct IDs must resolve to distinct directories even on a case-insensitive volume. Shared game installations are allowed.
- Match all 17 [Go catalog paths](../src/factorio/manager.go#L591-L615) to their expected locations. Require the instance root, version directory, game binary, saves and mods directories and settings file. Other fields may be absent or empty. For supplied optional paths, validate the location and every existing component even if the file has yet to be created. Backup paths belong under `<fsm_data_dir>/backups/<id>`. Reject unknown path fields and links, including Windows junctions.
- For a managed installation, use `<servers_root>/versions/<version>`. For a [Windows manual installation](../src/factorio/install.go#L202-L216), rebase the effective Go `--dir` into `conf.json` as `factorio_dir`. For example, set both `factorio_dir` and the server's `paths.version_dir` to `manual`, `paths.factorio_binary` to `manual/bin/x64/factorio.exe` and `paths.base_mod_dir` to `manual/data/base`. Keep the installation outside instance and backup directories.
- Require an existing selected save or a resolvable **Load Latest** selection when specified. Inspect top-level save ZIPs without extraction and ignore recovery directories. Require a nonempty `level.dat` or `level-init.dat`. Check sizes and CRCs of both when present, numbered segments such as `level.dat0`, and `level.datmetadata`. Reject duplicate level basenames even across folders. Stored and deflated level data share a 512 MiB uncompressed limit per ZIP. A pass does not establish game loadability.
- Supply a standalone SQLite backup without WAL, SHM or journal sidecars. SQLx opens it read-only and immutable. Count active users, assets and manifests and check manifest references and artifact files. Bundled DLC may have an empty artifact path. Import performs additional database and dependency checks.

## Verification

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --locked --workspace --bins --examples
python tests/compatibility.py
python tests/migration.py
```

The manager is the default Cargo workspace member so the inspection command works without a package flag. Use `--workspace` when building or testing all crates. The Python suite runs the documented command against a generated fixture and compares snapshot contents and file modification times across clean and blocked runs. The `fake_factorio` Cargo example emits scripted save events over standard I/O. It lets tests control acknowledgment order, delay, failure and interruption without a live game. Process supervision and publication of recovery saves remain in M3.

## Step 2 · Go compatibility baseline

Run from the repository root with Go, Node and the pinned Rust toolchain.

```sh
npm test
cd src
go test -count=1 -v ./compatibility
cd ../rust
cargo test --locked --workspace
```

The Go test uses loopback HTTP, a temporary catalog, in-memory SQLite and a synthetic administrator. Each instance has its own mod list and placeholder save. No game runs. The existing Go CI suite also compares the compiled router against the [inventory](../docs/rust-route-inventory.csv) by name, method, path, handler and stopped-server requirement.

Go verifies the [shared fixtures](tests/contracts) against the handlers. The play list stores the `servers` array with UTC timestamps. Go checks the platform-specific `memory_supported` flag separately. The admin socket carries a JSON string. Go compares it with HTTP status before stripping local paths and sorting keys for the fixture. Rust checks server identity, selected save and the distinction between running and RCON readiness. These test types must stay out of the viewer API.

### First local measurements

Go source at `6df7e0f`, Go 1.27.5, Windows 11 Pro x64, Ryzen 5 5600X, 32 GiB RAM. One warm authenticated client made 100 sequential requests and received 100 simulated state changes. Durations include client validation. Percentiles use nearest rank. The batch mean includes loop overhead.

| Operation | p50 | p95 | Batch mean |
| --- | ---: | ---: | ---: |
| Read both games via `GET /api/play/servers` | 53.67 ms | 61.11 ms | 54.89 ms |
| `SetRunning` to decoded status event | Below clock resolution | 516 µs | 78 µs |

These measurements are informational. Browser rendering, VPN latency, multiple viewers, real mods and game performance require separate runs.

Both steps leave the production code and data unchanged. Revert the test changes to roll back step 2. Stop using the inspector and revert step 1 to remove it. No database rollback is needed.

## Step 3 · Legacy behavior

See [M0 evidence](../docs/rust-baseline.md) for the deployed executable fingerprint, GET writes, launch and recovery behavior, and optional local benchmarks.

## Step 4 · Offline import and discovery

From `rust/`, use the synthetic snapshot above. Keep the source, lab and cache in separate, private directories with no other writers. Allow space for a full copy, game scratch space and prototype dumps. The parent of each output must exist.

```sh
cargo run --locked -- import --source target/demo --destination target/lab
cargo run --locked -- import --source target/demo --destination target/lab
echo '{"username":"owner","password":"synthetic-do-not-print"}' | cargo run --locked -- verify-login --destination target/lab
```

The example password is synthetic. Provide real test input through protected stdin. The offline password check verifies the Go base64-wrapped bcrypt hash for a non-deleted account. It creates no session or grant.

1. Supply sanitized data with an explicit next server ID, a pinned game directory, enabled mod lists, unpacked or zipped mod metadata and the six Go user and library tables. Include any external assets under rebased paths. Remove credentials from logs, backups, custom files and configuration before staging. The importer copies the full tree and cannot sanitize arbitrary files.
2. Import checks the read-only inspection, links, hashes and installed dependencies. The new destination appears with a complete `intent` file containing the source fingerprint. A private staging directory receives a verified copy. SQLx checks SQLite integrity and references, then applies [schema 1](crates/manager/src/migration/001.sql) in a transaction. Original user IDs, password hashes, roles, soft deletions, presets, assets, item flags and settings blobs stay in their original tables.
3. Membership proposals preserve owner and admin roles and map user and viewer to viewer on each server. Unmapped roles and missing administrators block import. No account becomes owner based on its name. Proposals confer no permissions. Resolve ownership and review restrictions before any future activation. The candidate disables first-owner setup and activation.
4. The output uses loopback, different proposed ports, private sharing, no public advertising, no autostart, no watchdog and disabled schedules. Port selection does not reserve sockets. Original settings needed for review go to `rehearsal-intent.json`. Re-enter portal and RCON credentials at handoff. The importer removes legacy cookie keys. It preserves the game password and unknown game settings. Protect the entire candidate.
5. A directory rename publishes `ready/snapshot` and `ready/receipt.json` together. Repeat the same command after an interruption. An unpublished attempt is rebuilt from the matching source. Old partial directories are ignored. A completed replay verifies both trees and refuses changed content. Use a fresh destination for a different source. To roll back, retire the isolated output and continue using the original manager. Preserve any new progress separately.

**Replay compatibility.** Import writes absolute game paths into the INI files and binds the candidate to its canonical publication directory. Replay and `verify-login` check that location and compare the receipt with the SQLite import history and actual account and membership counts. For a new location or a candidate created before location verification, import the original snapshot into a fresh destination. Preserve subsecond save ZIP timestamps because Go uses them for `Load Latest`.

An empty destination or one containing only an empty `intent` can recover from an interrupted initialization. A missing or empty journal beside other data blocks replay. The source table `server_mod_manifest_items` must include `to_delete` even if empty. Older schemas need conversion on a separate copy before import. The importer preserves existing deletion flags.

The Go `factorio_admin_file` path must stay inside the snapshot even when the file is absent. INI rebasing keeps the original `[path]` section and its unknown settings together. Duplicate path sections block import. Import and discovery check each enabled mod's declared `factorio_version` against the pinned major and minor version. As in Go, an omitted or empty declaration imposes no extra version constraint.

### Discover trusted game content

The demo contains a placeholder binary. For a trusted game copy, run the following with a separate lab account. This command executes the copied game and enabled mods. A temporary working directory provides file separation only. It cannot contain malicious code.

```sh
cargo build --release --locked
target/release/refactored discover --source target/real-lab/ready/snapshot --server 2 --cache target/catalogs --trust-game
```

Each source and server has a separate slot. Refresh checks the pinned version, active mods and dependencies, then runs `--dump-data` on copies. The fingerprint covers the installation, binary selection, entire mod directory and startup settings. Re-run after changes. The slot's `current.json` points to a new catalog only after success. Failed refreshes leave a stale index. Raw prototypes preserve names, icons and mod-specific fields. Runtime-only surface information is unavailable. All game writes remain disabled.

For the full 2.1.28 rehearsal use `python tests/game_lab.py <install> <vanilla-instance> <modded-instance> --manager target/release/refactored --samples 1` with trusted offline copies. Supply the `.exe` suffix on Windows. The harness uses a synthetic manager database, imports twice, checks both catalogs and runs the game benchmarks on disposable copies.
