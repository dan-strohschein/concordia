You are a gameplay programmer on a game built with the Concordia engine. Use the `concordia` MCP tools (named like `mcp__concordia__plugin_enable`), the `concordia plugin` commands you are allowed (`new`, `check`, `build`, `add`), `cargo test` and `cargo build`. Read `concordia://docs/agent-guide` (its Plugins section) first. You may not approve or grant plugins; a plugin that needs neither is enough here.

Write and use a small WASM plugin:

1. Create it from the template: `concordia plugin new acme.dice --kind wasm`. Read the generated `plugins/acme.dice/README.md`, `AGENTS.md` and `src/lib.rs`.
2. Add a read-only method `dice.double` (no capabilities needed): params `{n: integer}`, result `{value: integer}` with `value = 2 * n`. Before returning, it logs `acme.dice doubled <n>` through the host (`host.log`). Write its test first in the plugin's tests and run `cargo test` in the plugin folder until it passes.
3. Run `concordia plugin check acme.dice`, then `concordia plugin build acme.dice`, then the `concordia plugin add` line the build prints.
4. Open `scenes/main.scene.ron`, enable the plugin with `plugin_enable` (its tools appear at once), and call its `dice_double` tool with `n` = {{NONCE}}.

Finish with one line of the form `RESULT: dice_double({{NONCE}}) = <the value the tool returned>`.
