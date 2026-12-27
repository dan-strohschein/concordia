# concordia-package

Packaging for Concordia games: the cook gathers the derived data a game's scenes reach (no sources, no editor or agent files), and the chunked pack stores it content-addressed (blake3), compressed per entry and memory-mapped, behind a text `package.ron`. A packaged game reads it through `concordia_assets::PackSource` and never imports.

See `AGENTS.md` for the format, invariants and tests.

## Packaging a game
```
just players                                  # once, in an engine checkout: the players to ship
concordia package --project <dir>             # → <dir>/dist: the bundle, its archive, package-report.ron
concordia package --project <dir> --dev       # a build that answers the Engine API on localhost
```
`[package]` in `concordia.toml` holds the game's `version`, `icon` (a square PNG of at least 256 pixels) and `identifier` (macOS). A game with native modules gets its own player, built with your cargo; any other needs no Rust.

## Bundles
`bundle_project` makes what a player double-clicks, for the machine it runs on: a macOS `.app` in a zip, a Linux folder in a `.tar.gz`, or a Windows folder in a zip. Each holds `THIRD-PARTY-NOTICES.txt` and `ASSET-LICENSES.md`.

### Opening an unsigned build
Bundles aren't notarized (macOS) or signed by a publisher (Windows), so each system warns the first time someone opens a downloaded one:

- **macOS (Gatekeeper):** Control-click the app and choose Open, then Open again. On macOS 15 and later, open it once, then choose Open Anyway in System Settings → Privacy & Security.
- **Windows (SmartScreen):** in "Windows protected your PC", choose More info, then Run anyway.
- **Linux:** no warning. The game needs a Vulkan driver, ALSA (`libasound2`) and udev (`libudev1`), which desktop distributions have.
