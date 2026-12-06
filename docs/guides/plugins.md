# Plugins (Evolve: `concordia-evolve`, `concordia plugin`)

Evolve plugins add components, systems, Engine API methods, importers, gen providers and Studio roles to a project. A plugin is a folder with an `evolve.toml` (the role of Unreal's `.uplugin`); a project enables it in `concordia.toml [plugins]`, and `evolve.lock` records exactly what was enabled, approved and granted. The formats are in `crates/concordia-evolve/AGENTS.md`; trust and capabilities in ADR-0141.

This guide covers the command line. Loading, the Engine API methods (`plugin.list|enable|disable|reload|check`) and writing a plugin come with later M6 steps.

## The command line
Every command takes `--project <dir>` (default: the current folder). They edit `concordia.toml` and `evolve.lock` directly, so run them with the editor closed, or reopen the project afterwards.

### `concordia plugin add <path>` or `add <git-url> --rev <40-hex commit>`
- Reads the plugin's `evolve.toml`, checks its licence, resolves it with the project's enabled plugins (engine and Evolve API ranges, dependency versions), then writes its `[plugins]` entry and its `evolve.lock` entry.
- **Paths** are stored project-relative with `/` (a sibling folder becomes `../shared/x`).
- **Git sources** must pin a full commit: a branch or tag is refused. The checkout goes to `.concordia/evolve/git/<rev>` (git-ignored) and is reused while it is at that revision.
- **Dependencies first:** a plugin whose dependency the project doesn't have is refused, naming it; add the dependency, then the plugin.
- **Licences** outside the engine's permissive policy (`deny.toml`) are refused unless you pass `--license-override "<reason>"`, which `[plugins]` and the lock record.
- **Nothing is approved or granted.** For native modules it prints the `concordia plugin approve <id>` line; for WASM modules it prints each declared capability as a `concordia plugin grant` line.
- Your `concordia.toml` keeps its comments, spacing and key order: only the plugin's own line changes. Adding a plugin again updates it and keeps its grants; an approval stays valid only while the content hash is unchanged.

### `concordia plugin remove <id>`
Removes the entry from `[plugins]` and `evolve.lock`. It is refused while another plugin depends on it, naming them. The plugin's files stay.

### `concordia plugin list [--json]`
One row per plugin, sorted by id: version, source, enabled, approval (`approved`, `needs approval (not locked | not approved | hash changed)`, `not required` without native modules) and grants. `--json` prints `{ "plugins": [...] }` with the locked hash and the approval record; the output is the same for the same files.

### `concordia plugin check [<id>] [--json]`
Reports problems, each with a suggestion, and exits 1 if any is an error:
- **manifest:** a missing or invalid `evolve.toml`, or an id that differs from its `[plugins]` key;
- **schema:** `[provides]` names: components must be `<plugin-id>.<Type>`, methods `<last-id-segment>.<verb>`;
- **license:** outside the policy without `license_override`;
- **capability:** grants the manifest no longer declares, wider than declared, `net`, or grants on a plugin without WASM modules (a warning);
- **lock:** not locked, a changed source, version or content hash, a native plugin without a current approval, and lock entries the project no longer lists (a warning);
- **resolution:** missing dependencies, version conflicts and cycles.

Tool definitions over 2k tokens (decision D5) are reported once plugin methods load.

### `concordia plugin approve <id>`
Approves the plugin's content as it is on disk now: `evolve.lock` records `approved = { hash, by, at }`. Native modules load only with an approval of their exact content hash; any change to the files needs a new approval.
- **The approver** is `human:` plus your `git config user.name`, lowercased with other characters as `-` (e.g. `human:dan-strohschein`), or `$USER` without one. No flag sets it.
- Review the code first: native plugins run with the engine's full privileges.

### `concordia plugin grant <id> <capability>[=<item>,…]` and `revoke`
- Capabilities: `fs.read` and `fs.write` (project-relative folders), `api.read` and `api.mutate` (Engine API method globs such as `scene.*`), `assets.import` (importer names). `=true` means everything; no `=` means everything the plugin declares.
- Grants add up: `grant x fs.read=assets` then `grant x fs.read=data` leaves `["assets", "data"]`. A grant never reaches beyond the plugin's declaration.
- `net` is declared only: it cannot be granted in this version.
- `revoke <id> <capability>` takes the whole capability back; `revoke <id> fs.read=assets` takes back one folder.
- When a WASM plugin uses a capability it lacks, the engine answers −32020 `CapabilityDenied`, and its first suggestion is the exact `grant` line.

## Human-only, CLI-only
`approve`, `grant` and `revoke` have no Engine API method and no MCP tool, by design (ADR-0141): an agent can propose a plugin and run `add`, `list` and `check`, but trusting code and widening its sandbox are a person's decisions. In an Agent Studio project, the `pre-tool-use` hook also refuses `concordia plugin approve|grant|revoke` to every agent's shell, whatever its role's allowlist says. Unreal has no approval step, because its plugins are trusted code; this is a deliberate difference.

## Plugins in a running engine (6.5b)
With a `[plugins]` section the engine adds the `plugins` module, and every enabled plugin loads when the engine starts. Agents and the editor use the `plugin.*` methods (MCP tools `plugin_list`, `plugin_enable`, …):
- `plugin.list`: each plugin's version, module kinds, whether it is enabled and loaded (and why not), its approval state and grants, and the methods, components, systems, importers and gen providers it adds.
- `plugin.enable {"id": "acme.hello"}` is **live**: the plugin loads, its methods become tools at once (MCP clients get `tools/list_changed`), its components register, and its systems run from the next `sim.play`. It writes `concordia.toml` as one undo step (`txn.undo` disables it again), so a scene must be open. A native plugin must be approved first; enabling an unapproved one is refused with the `approve` line.
- `plugin.disable {"id": …}` follows Unreal: the plugin's tools go at once; its components already in the open scene stay typed until the next `scene.open`, which keeps them as read-only opaque components (saved byte for byte). It is refused while a play world exists, naming the entities that hold the plugin's components: `sim.stop` first.
- `plugin.reload {"id": …}` swaps in a plugin's current build (hot reload).
- `plugin.check` runs `concordia plugin check`'s checks, warns about plugin tool definitions over 2k tokens, and lists **missing plugins**: plugins whose components the open scene keeps opaque, with the component names and how many entities hold them. `plugin.enable` (or `concordia plugin add`) brings them back.

Plugin edits are attributed to `plugin:<id>` in the journal. An MCP server attached to the editor's engine sees the plugin tools too.

### Plugin roles and skills in Agent Studio
A plugin may ship Studio roles and skills. They never join the team by themselves: the admin lists them in `studio/team.toml`, then runs `concordia studio sync`:

```toml
[plugins."acme.hello"]
roles = ["greeter"]    # synced as .claude/agents/plugin-acme-hello-greeter.md
skills = ["greeting"]  # synced as .claude/skills/plugin-acme-hello-greeting/SKILL.md
```

A plugin role names each engine tool explicitly (no `*` patterns), and default roles never gain a plugin's tools.
