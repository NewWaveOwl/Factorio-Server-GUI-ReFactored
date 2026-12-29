# Rust migration

## Step 1 · Inspect an offline snapshot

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
- Check IDs, physical instance directories and game or RCON ports for conflicts. Distinct IDs must resolve to distinct directories even on a case-insensitive volume. Shared game installations are allowed.
- Match all 17 [Go catalog paths](../src/factorio/manager.go#L591-L615) to their expected locations. Require the instance root, version directory, game binary, saves and mods directories and settings file. Other fields may be absent or empty. For supplied optional paths, validate the location and every existing component even if the file has yet to be created. Backup paths belong under `<fsm_data_dir>/backups/<id>`. Reject unknown path fields and links, including Windows junctions.
- For a managed installation, use `<servers_root>/versions/<version>`. For a [Windows manual installation](../src/factorio/install.go#L202-L216), rebase the effective Go `--dir` into `conf.json` as `factorio_dir`. For example, set both `factorio_dir` and the server's `paths.version_dir` to `manual`, `paths.factorio_binary` to `manual/bin/x64/factorio.exe` and `paths.base_mod_dir` to `manual/data/base`. Keep the installation outside instance and backup directories.
- Require an existing selected save or a resolvable **Load Latest** selection when specified. Inspect top-level save ZIPs without extraction and ignore recovery directories. Require a nonempty `level.dat` or `level-init.dat`. Check sizes and CRCs of both when present, numbered segments such as `level.dat0`, and `level.datmetadata`. Reject duplicate level basenames even across folders. Stored and deflated level data share a 512 MiB uncompressed limit per ZIP. A pass does not establish game loadability.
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
