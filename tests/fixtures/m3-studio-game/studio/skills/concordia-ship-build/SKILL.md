---
name: concordia-ship-build
description: "Packages the game for this machine's platform and reads the report: sizes by kind, missing shader variants, warnings, assets with no stated licence and native code."
when_to_use: "Use when a task asks for a build of the game to hand out or test, or a packaged game misses something it has in the editor."
user-invocable: false
---
# Shipping a build

`mcp__concordia__package_build` makes what a player double-clicks: a macOS app, or a Linux or Windows folder, with its archive. It builds for the machine it runs on only; other platforms come from their own machines or CI.

## Before you build
1. Save the scene. A package holds what is on disk; unsaved changes are left out, with a warning.
2. Build the script modules (`cargo build ...`, see `concordia-scripting`). WASM modules ship from their built `.wasm`. Native modules and plugins are built again from their `source` and linked into the game's own player, so they need Rust and an engine checkout on this machine. Players need neither.
3. Check `[package]` in `concordia.toml`: `version`, `icon` (a square PNG of at least 256 pixels in the project) and `identifier` (macOS). If one must change, say so in the task: a human or the director owns that file.

## Build and wait
1. `mcp__concordia__package_build {"out": "dist"}` returns at once. `out` is a project folder; an earlier bundle there is replaced, and a folder that isn't a bundle is refused.
2. `mcp__concordia__package_report {}` answers `running` with its `seconds` until the build ends. The first build takes minutes, so do other work between checks. Only one build runs at a time.

## Read the report
It is also saved as `dist/package-report.ron`.
- `ok: false`: `error` says why. A cargo error names the crate and line; fix it and build again.
- `missing_variants`: shaders the game needs that don't compile, each with the compiler's `reason`. Any of them stops the build. The fix is in the material, effect or graph it names, which belongs to its artist.
- `warnings`: problems that didn't stop it, such as a module that isn't built or an effect description that couldn't be read. Clear each one or explain it in the task.
- `unstated_licences`: shipped assets whose licence the project doesn't state. Never guess a licence; list them for the director.
- `native_code`: the modules and plugins linked into the player.
- `sizes`: what each kind of data takes. Report the largest ones and what changed since the last build.

## Dev builds
`mcp__concordia__package_build {"out": "dist", "dev": true}` makes a game that answers the Engine API on this computer only, with a token it prints when it starts, so tests can drive the real build. Its version ends in `+dev`. Never hand one to players. `"loose": true` writes the pack as separate files, for debugging only.

## Output contract
In the task comment: the archive's path and size, the version, whether it is a dev build, the largest kinds, and every missing variant, warning and unstated licence that is left, with who should fix it.
