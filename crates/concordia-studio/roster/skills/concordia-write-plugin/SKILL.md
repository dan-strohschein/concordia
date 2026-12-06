---
name: concordia-write-plugin
description: "Writes an Evolve plugin (native or WASM): generate it with `concordia plugin new`, edit its component, system and method test-first, then `plugin check`, `plugin build` and `plugin add`, and hand approval or grants to a human."
when_to_use: "Use when a task asks for a new engine extension (a component, system, Engine API method, importer or gen provider) packaged as a plugin rather than as a game script."
user-invocable: false
---
# Write a plugin

A plugin extends the engine itself: reflected components, systems, Engine API methods (they become MCP tools once the plugin loads), importers and gen providers. Everything it adds is namespaced by its id, `vendor.name`: components and systems `vendor.name.<Item>`, methods `name.<verb>`. The full guide is `docs/guides/plugins.md` in the engine.

Pick the kind first:
- **wasm** (the default choice): sandboxed. It gets no capabilities until a human grants them, and it can't touch the network.
- **native**: a trusted library, for speed or native libraries. It loads only after a human reviews and approves its exact content.

## Steps
1. **Generate.** `concordia plugin new <vendor.name> --kind wasm` (or `--kind native`) writes `plugins/<vendor.name>/`: `evolve.toml`, `Cargo.toml`, `src/lib.rs`, `tests/plugin.rs` and an `AGENTS.md`. A bad id or a folder that isn't empty is refused with a suggestion; take it.
2. **Read the plugin's `AGENTS.md`.** It names the invariants: namespaced names, no state between runs, deterministic systems, edits only through the host.
3. **Test first.** Change `tests/plugin.rs` to describe what the plugin must do, run `cargo test` in the plugin folder, and see it fail for the right reason.
4. **Edit** `src/lib.rs`: replace the template's `Counter`, `tick` and `spawn` with yours. Keep system logic in pure functions the tests call. Declare every component, system and method in `evolve.toml`'s `[provides]`, and for WASM every capability a method's host calls need in `[capabilities]` (for example `api.mutate = ["entity.spawn"]`). Never declare `net`.
5. **Run `cargo test`** until it passes.
6. **Check.** `concordia plugin check <vendor.name>` reports manifest, naming, licence and capability problems, each with a fix. Fix them all.
7. **Build.** `concordia plugin build <vendor.name>` builds the module where `evolve.toml` says (native: a library; WASM: `wasm32-wasip2`, release).
8. **Add.** `concordia plugin add plugins/<vendor.name>` enables it in the project and locks its content hash, with nothing approved or granted. Run it again after every rebuild so the lock matches.
9. **Report** in the task: the plugin's id, kind, what it provides, the test results, and the exact line the human must run (below).

## Hand off to a human
The plugin is not trusted yet. A human reviews its code and then runs one of these:
- native: `concordia plugin approve <vendor.name>` (again after every change, since approval is tied to the content hash);
- WASM: `concordia plugin grant <vendor.name> <capability>` for each capability `plugin add` printed (`concordia plugin revoke` takes one back).

**Never run `approve`, `grant` or `revoke` yourself,** and never edit `evolve.lock` by hand: trust is a human decision. Studio's hook refuses those commands to agents, and no MCP tool performs them. Put the line in your task comment and move the task to review.
