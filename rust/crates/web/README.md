# M2 · Read-only viewer preview

The instructions here serve static samples. For account management, server-scoped API data and WebSocket updates, use the [embedded dashboard lab](../../DASHBOARD.md).

This standalone Leptos application exercises the [viewer overview](https://www.figma.com/design/9zfrhgDdZbRJP8Lcs9NgRf/Factorio-Server-GUI-Renewed?node-id=11-66) with two fictional running servers. All numbers are sample snapshots. The browser loads only local static assets. Refresh requests a new sample from the in-memory client. No manager, authentication, VPN, WebSocket or Factorio process is involved.

## Run locally

From `rust/crates/web`, use the repository Rust toolchain, Python 3.13 and the wasm-bindgen CLI version matching this directory's lockfile.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.131 --locked
python bundle.py
python -m http.server 8080 --bind 127.0.0.1 --directory dist
```

Open [the local viewer](http://127.0.0.1:8080/). Select **Iron Valley** for the vanilla server with no players. Switch back to **Orbit Works** for the modded sample. Use **Refresh** to keep the current summary visible while loading. The sample modpack labels demonstrate the design only and imply no game or mod compatibility.

## Verify

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
python bundle.py
python -m pip install playwright==1.60.0
python -m playwright install --only-shell chromium webkit
python browser_test.py
```

The browser tests serve `dist/` on an ephemeral loopback port. Chromium and WebKit check failed JavaScript and WASM downloads, 390 px, 414 px and 1160 px layouts, asset dimensions, keyboard focus, refresh and rapid switching with a controlled clock.

## M2.3 · Dashboard navigation

The viewer uses native fragment links so the static host can serve every bookmark. The six destinations share one server selection and one refresh task. Back and Forward follow navigation history. Reload keeps the page and starts a fresh sample session on Orbit Works. The URL carries no account or session state.

| Fragment | Preview |
| --- | --- |
| `#overview` | Server metrics, ten-minute sample resource history, map preview, activity and players |
| `#map`, `#map/Atlas` | Select a player from the list or map to inspect position and time online |
| `#production` | Compare sample science pack production and consumption per minute |
| `#research` | Current research, queue and a link back to production |
| `#mods` | Six example entries from the modded sample and an empty vanilla list |
| `#saves` | Current save, earlier saves and available backups |

Switching servers clears the player selection. Iron Valley has no map or telemetry fixture and reports those gaps explicitly. The graph and terrain use static design assets, with markers positioned from sample coordinates. Live data, history controls, map layers, search and management actions remain outside this preview.

The navigation wraps into a grid on narrow screens. `browser_test.py` runs the navigation journeys in Chromium and WebKit at 390, 1160 and 1360 px, in addition to the existing overview checks.

## M2.2 · Reusable components

The [viewer overview](src/views.rs) is the working example. Its components share the Figma viewer palette, type styles, spacing and bevels in [theme.css](theme.css). Keep reusable styles in [components.css](components.css) and page layout in [overview.css](overview.css).

| Component | How to use it |
| --- | --- |
| `Brand`, `Icon` | Use the bundled Server / Flat logo and decorative SVGs beside text labels. |
| `ServerPicker` | Supply the available servers and a selection callback. The control passes the selected ID. |
| `StatusBadge`, `ActionButton` | Bind display text and availability through read-only signals. During a pending operation the action retains focus and ignores activation. |
| `Panel` | Supply a title, icon, optional caption and children. The title names the accessible region. |
| `Metric`, `Meter` | Display the original value and unit. Supply a meter for a known limit. The bar clamps to 0–100% and disappears for non-finite values or invalid limits. |

Choose the accent from the metric or player data. Reordering cards or list entries must preserve the corresponding colors. The browser tests verify this using copies of the CPU card and Atlas row. The activity caption demonstrates a per-server value, five minutes on Orbit Works and ten on Iron Valley.

## Boundaries

The web crate has its own Cargo workspace and lockfile so that browser dependencies build independently of the native inspector. The parent Rust toolchain file applies to both. Keep the CLI version and workflow checksum in sync with the web lockfile.

- `models.rs` defines sample summaries, players and events. Static sample strings will give way to owned, authorized data at integration.
- `services.rs` provides the asynchronous client interface and simulated snapshots.
- `viewmodels.rs` owns selection, request identity, retries and display state. Switching servers cancels the previous task. A transient failure keeps only the selected server's last result and retries after five seconds. Denial clears that result and stops retries.
- `views.rs` and `components.rs` render the current state and send commands to the ViewModel.

Account flows, VPN integration and native embedding remain separate steps. Reverting M2.3 restores the M2.2 overview. There is no runtime data to migrate.

## Assets

The logo, icons, sample terrain, plots and sprite strips come from the project's [Figma viewer frames](../../../docs/app-design.md#dashboard). The local Latin WOFF2 files come from Fontsource 5.3.1 packages for Titillium Web, Barlow and Roboto Mono. Their licenses are included in `assets/`.
