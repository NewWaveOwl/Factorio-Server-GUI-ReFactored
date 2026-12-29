# M0 · Compatibility evidence

Recorded 2026-12-29. The running Windows manager matches the local executable byte-for-byte by SHA-256 `4e76212fa246cad3225f639648f28f4fa32d3017d54e947eec11c19763383e3b`. The embedded Git revision is `5bb501788b1911d0e4df005b6998a2f384634b24` with local modifications, Go 1.27.5 and Factorio 2.1.28. Git alone cannot reconstruct this deployment. The repository Go and UI sources under test match `ca13cda`. Repeat the identification before cutover.

## HTTP, UI and launch

[Shared contracts](../rust/README.md#step-2--go-compatibility-baseline) cover login, status, per-room messages and loopback timing. [List](../ui/play/servers.test.mjs) and [save](../ui/play/saves.test.mjs) tests distinguish retries, denial, failure, empty lists and running selections.

The [GET sweep](../src/compatibility/effects_test.go) separates eight explicit commands from the other 50 inventory GETs. It checks changes to file contents, timestamps, directory entries and SQLite writes with absent and populated optional state. It runs in a disposable working directory with outbound HTTP blocked. The version and portal calls exercise offline paths. This does not establish behavior of external providers, successful network calls, in-memory caches or all possible inputs.

Ten reads write local state. Config reads can rewrite both existing and missing files. Preset listing creates a directory. Both manifest reads, both installed-mod lists and three pack reads can initialize missing data. [Replacement rules](rust-migration.md#get-requests-and-side-effects) keep these writes out of Rust GETs.

[Launch tests](../src/factorio/compatibility_launch_test.go) capture named saves, latest, paths containing spaces, admin list, RCON redaction and the custom glibc loader without executing a game. [Windows tracker tests](../src/factorio/stop_windows_test.go) cover timeout, stale completions, both event orders and retries. The [publication test](../src/factorio/compatibility_windows_test.go) reproduces a zero-byte level replacing the good world. A locked target and a staged file moved away before publication leave it unchanged. This simulates interruption at the rename boundary. Require the opposite corrupt-save verdict for M3.

Run `go test -short -count=1 ./compatibility ./factorio` from `src/` on Windows. Run `npm test` at the repository root. The existing CI matrix includes the inventory check and Linux tests.

## Optional local measurements

Windows 11 Pro x64, Ryzen 5 5600X, 32 GiB. These measurements describe the lab only. No live game was launched or stopped. No player or network data is included.

| Measurement | Samples | Median | p95 |
| --- | ---: | ---: | ---: |
| Vanilla save, launch through 60 benchmark ticks and exit | 20 | 0.779 s | 0.817 s |
| Modded save, same test | 20 | 3.519 s | 3.840 s |
| Fresh Edge 159 context, navigation to two server buttons | 30 | 1.141 s | 1.163 s |

Use `python rust/tests/game_lab.py <trusted-2.1.28-install> <vanilla-instance> <modded-instance>` on **offline copies** with Python 3.13. It copies the installation, mods, startup settings and newest direct ZIP for each game to temporary storage. This executes trusted game and mod code. Use a dedicated lab account. The result includes process startup and world loading.

Run `node rust/tests/browser_lab.cjs <built-app-directory>` with playwright-core and Edge installed. The local preview bundle had SHA-256 `4e487ae99d5606b18f9e68c47e2392b38df7941fd9f667cf69c090fbcb31adff`. The test serves static files and synthetic API responses in memory. The browser process stays warm. M2 still needs a real VPN client and end-to-end rendering measurements.

Rollback consists of reverting the test and documentation commit. No production code, release, server state or database changed.
