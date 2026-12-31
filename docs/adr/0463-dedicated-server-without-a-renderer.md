# ADR-0463: The dedicated server is the player's package loading without the renderer
- Status: Accepted (M22 gate, 2026-12-31; proposed M22 22.4a, 2026-12-30)
- Date: 2026-12-30
- Builds on: ADR-0400 (the player and packages), ADR-0460 (networking)

## Context
A server runs on machines with no graphics card, screen or sound, and should be small. The play-time composition (`concordia-runtime`) linked the renderer, the RHI, windows and the audio device unconditionally, and so did package reading.

## Decision
1. **Features, on by default,** in the crates that mix the two: `concordia-runtime` `render`, `concordia-package` `cook`, `concordia-player` `window`, `concordia-platform` `window`, `concordia-audio` `device`, `concordia-cloth` `gpu`. Nothing changes for other users of these crates.
2. **The renderer's settings types moved to `concordia-render-types`** (`settings`), so one `concordia.toml` parses in both builds. The renderer re-exports them.
3. **`concordia-runtime`'s `graphics` module holds everything the renderer adds to other modules;** `no_graphics` stands in for it and registers the render components' types only, so the same scenes load.
4. **`concordia-server` uses `concordia-player` as a library** (`Launch::prepare_in`, without `window`): one way to open a package. Players join with `--connect` and `--server-cert`.
5. **UI stays linked.** `concordia-ui` lays out and runs widgets on the CPU; its drawing is in the renderer. UI scripts and components therefore load on a server.
6. **Cloth isn't solved and sound isn't mixed on a server.** Both are presentation. When a sound ends comes from the simulation clock, so `AudioFinished` still arrives.
7. **The tick rate isn't a server setting,** although the plan listed it. Clients predict and interpolate at the game's `[sim] rate_hz`.

8. **`concordia package --server` ships the lean binary only.** The binary says whether it links the renderer (`--describe-build`), and the packager refuses one that does. The package has no shaders, so it needs no shader compiler. Servers are packaged on Linux, for Linux.

## Consequences
- A server's package still holds its textures and meshes, which it mostly doesn't read. Leaving them out needs the cook to know which meshes colliders use.
- The notices of a server come from the workspace's dependency tree, so they also credit libraries only the player links.
- A server matches its clients' build identity: the identity covers the engine version, the protocol and the game's code, not the renderer.
- Cargo joins features across a workspace build, so only `cargo build -p concordia-server` gives the lean binary. The hygiene test and the server's own test ask for exactly that build.
- A game that reads something back from the renderer in gameplay gets nothing on a server.
