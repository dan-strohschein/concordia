# Plugins (Evolve: `concordia-evolve`, `concordia plugin`)

Evolve plugins add components, systems, Engine API methods, importers, gen providers and Studio roles to a project. A plugin is a folder with an `evolve.toml` (the role of Unreal's `.uplugin`); a project enables it in `concordia.toml [plugins]`, and `evolve.lock` records exactly what was enabled, approved and granted. The formats are in `crates/concordia-evolve/AGENTS.md`; trust and capabilities in ADR-0141.

This guide covers your first plugin, the kinds of plugin and how far each is trusted, the command line, plugins in a running engine, writing WASM, native and process plugins, the engine's first-party plugins, and how Evolve compares with other engines.

## Kinds of plugin and trust
A plugin's modules are one kind, declared in `evolve.toml`'s `[[module]]` (`kind`):

| Kind | What it is | Trust | Before it loads | Its edits |
|---|---|---|---|---|
| `wasm` | a WebAssembly component (`concordia:evolve/plugin@0.1.0`) | sandboxed: fuel, no network, no files or methods unless granted | nothing to approve; it gets only the capabilities `concordia plugin grant` recorded | `plugin:<id>` |
| `native` | a Rust dylib on the native C ABI (or linked into the binary) | full engine privileges | a human approves its exact content hash and library hash (`concordia plugin approve`) | `plugin:<id>` |
| `process` | a program the engine runs per request (a gen provider) | the user's privileges | the same human approval as native, checked again before every run | its output file |

The engine's first-party plugins (`concordia.obj`, `concordia.sfx`) are native and linked into the binary; the engine approves them itself, at hashes pinned in the binary (see "First-party plugins"). A plugin is either trusted by a person who looked at it, or sandboxed to what a person granted; an agent can do neither (see "Human-only, CLI-only").

## Your first plugin
Five commands, from an empty folder to a plugin a human can trust:

```sh
concordia plugin new acme.spinner --kind wasm     # or --kind native
cd plugins/acme.spinner && cargo test && cd ../..
concordia plugin add plugins/acme.spinner
concordia plugin build acme.spinner
concordia plugin add plugins/acme.spinner         # re-lock the built module
concordia plugin check acme.spinner
```

The template (one for both kinds, in `crates/concordia-evolve/templates/plugin/`) writes:
- `evolve.toml`: the id, the module (`build/acme_spinner.wasm`, or `build/acme_spinner` for native), `[provides]`, and for WASM the capability its method needs (`api.mutate = ["entity.spawn"]`);
- `Cargo.toml`: a `cdylib` + `rlib` on `concordia-evolve-api` (with `wasm` for WASM, a `dylib` feature for native), `concordia-reflect` and `concordia-script-guest`, in a workspace of its own;
- `src/lib.rs`: the component `acme.spinner.Counter { count, step }`, the system `acme.spinner.tick` (adds `step` every tick, through the pure `advance`) and the mutating method `spinner.spawn { step }`, which spawns a counter through `entity.spawn`;
- `tests/plugin.rs`: three tests (registration, the system's logic, the method on a fake host);
- `AGENTS.md` (the invariants, for agents editing it), `README.md` and `.gitignore`.

Replace the counter with your own items, keeping their names under the plugin's id, and test first. Then a human finishes: `concordia plugin approve acme.spinner` for a native plugin, `concordia plugin grant acme.spinner api.mutate` for a WASM one. In an Agent Studio project, the gameplay programmer drives these steps with the `concordia-write-plugin` skill and hands the last one to you; Studio refuses `approve`, `grant` and `revoke` to agents.

To share the plugin, `concordia plugin package plugins/acme.spinner` writes its archive and prints the hash the receiver will approve.

## The command line
Every command takes `--project <dir>` (default: the current folder). They edit `concordia.toml` and `evolve.lock` directly, so run them with the editor closed, or reopen the project afterwards.

### `concordia plugin add <path>` or `add <git-url> --rev <40-hex commit>`
- Reads the plugin's `evolve.toml`, checks its licence, resolves it with the project's enabled plugins (engine and Evolve API ranges, dependency versions), then writes its `[plugins]` entry and its `evolve.lock` entry.
- **Paths** are stored project-relative with `/` (a sibling folder becomes `../shared/x`).
- **Git sources** must pin a full commit: a branch or tag is refused. The checkout goes to `.concordia/evolve/git/<rev>` (git-ignored) and is reused while it is at that revision.
- **Dependencies first:** a plugin whose dependency the project doesn't have is refused, naming it; add the dependency, then the plugin.
- **Licences** outside the engine's permissive policy (`deny.toml`) are refused unless you pass `--license-override "<reason>"`, which `[plugins]` and the lock record.
- **Nothing is approved or granted.** For native modules it prints the `concordia plugin approve <id>` line; for WASM modules it prints each declared capability as a `concordia plugin grant` line.
- Your `concordia.toml` keeps its comments, spacing and key order: only the plugin's own line changes. Adding a plugin again updates it. Its grants stay only when its source and content hash are unchanged; otherwise they are dropped and `add` prints `grants dropped` with the lines that grant them again. An approval stays valid only while the content hash is unchanged.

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

### `concordia plugin build <id> [--target-dir <dir>]`
Builds each of the plugin's native and WASM modules and copies the result to the manifest's module `path`:
- **native:** `cargo build -p <its package> --features dylib` (the platform's extension added when the path names none). The new library changes the content hash, so it prints the `approve` line to run after reviewing.
- **WASM:** `cargo build -p <its package> --target wasm32-wasip2 --release` (`rustup target add wasm32-wasip2` once). The new `.wasm` changes the content hash too, so it prints the `concordia plugin add` line that re-locks it. Grants are tied to the content they were granted for, so a human grants the new build again.

Cargo's output goes to `--target-dir`, by default the plugin's `target/` (which the content hash skips).

### `concordia plugin new <vendor.name> --kind native|wasm [--dir <path>] [--engine <checkout>]`
Generates a plugin from the template (see "Your first plugin" above) into `--dir`, by default `<project>/plugins/<id>`. A malformed id is refused with a valid one to try (`Acme.Hello` → `acme.hello`), and so is a folder that isn't empty. Its `Cargo.toml` depends on the plugin SDK by path in Concordia's source checkout: `--engine`, else `$CONCORDIA_ENGINE_SRC`, else the checkout the `concordia` binary was built from.

### `concordia plugin package <dir> [--out <file>] [--json]`
Writes a reproducible archive of the plugin and prints its content hash, the same hash `concordia plugin approve` records for that content. The archive is an uncompressed POSIX ustar file: the files the content hash covers (everything except `target/` and `.git/` folders, at any depth; symbolic links are refused), sorted, under one `<id>-<version>/` folder, with fixed metadata (mode 0644, uid and gid 0, mtime 0). The same content gives the same bytes on any machine. The default output is `<dir>/target/package/<id>-<version>.tar`; an `--out` inside the hashed content is refused, since it would change what it archives.

### `concordia plugin approve <id>`
Approves the plugin's content as it is on disk now: `evolve.lock` records `approved = { hash, by, at }`. Native modules load only with an approval of their exact content hash; any change to the files needs a new approval.
- **The approver** is `human:` plus your `git config user.name`, lowercased with other characters as `-` (e.g. `human:dan-strohschein`), or `$USER` without one. No flag sets it.
- Review the code first: native plugins run with the engine's full privileges.

### `concordia plugin grant <id> <capability>[=<item>,…]` and `revoke`
- Capabilities: `fs.read` and `fs.write` (project-relative folders), `api.read` and `api.mutate` (Engine API method globs such as `scene.*`), `assets.import` (importer names). `=true` means everything; no `=` means everything the plugin declares.
- Grants add up: `grant x fs.read=assets` then `grant x fs.read=data` leaves `["assets", "data"]`. A grant never reaches beyond the plugin's declaration.
- `net` is declared only: it cannot be granted in this version.
- **Grants are tied to content.** A grant is for the plugin's content hash at the time. If the plugin's files change, the WASM host loads it with no grants (every gated call is −32020) until a human grants again; `grant` re-locks the current content first and prints the grants it dropped.
- **Trust paths are never grantable.** `fs.read` and `fs.write` refuse `true` (the whole project) and any folder that is, or lies inside, `evolve.lock`, `concordia.toml`, `plugins/`, `.git/`, `.claude/`, `.concordia/` or `.cargo/` (case-insensitive): writing any of them would let a plugin run native code. Grant a narrower folder such as `assets/out`. A hand-edited lock with such a grant refuses the load, and so does a granted folder that is a symlink to one.
- `revoke <id> <capability>` takes the whole capability back; `revoke <id> fs.read=assets` takes back one folder.
- When a WASM plugin uses a capability it lacks, the engine answers −32020 `CapabilityDenied`, and its first suggestion is the exact `grant` line.

## Human-only, CLI-only
`approve`, `grant` and `revoke` have no Engine API method and no MCP tool, by design (ADR-0141): an agent can propose a plugin and run `add`, `list` and `check`, but trusting code and widening its sandbox are a person's decisions. Unreal has no approval step, because its plugins are trusted code; this is a deliberate difference.
- **Run them yourself, in a terminal.** Each shows the plugin id, its source and content hash (and, for `grant` and `revoke`, the capability and scope), then asks you to type the plugin id. Anything else cancels with nothing changed. Run without a terminal (piped, or from an agent's shell), they refuse and change nothing. No flag skips this.
- **In an Agent Studio project,** the `pre-tool-use` hook also refuses `concordia plugin approve|grant|revoke` to every agent's shell, including quoted, escaped or chained spellings, whatever its role's allowlist says. Role allowlists never match a command that chains or redirects (`;`, `&`, `|`, `` ` ``, `$(`, `>`, `<`, a newline). The default path gate refuses agent writes to `evolve.lock` and `concordia.toml` (`plugin.enable` and `plugin.disable` still work).
- **These are defence in depth, not a wall.** An agent with an unrestricted shell can fake a terminal, and one that may run `cargo build` can run any code from a `build.rs`. Add Claude Code deny rules for the three commands to your project's `.claude/settings.json` (or your user settings), and don't give agents an unrestricted shell:

```json
{
  "permissions": {
    "deny": [
      "Bash(concordia plugin approve:*)",
      "Bash(concordia plugin grant:*)",
      "Bash(concordia plugin revoke:*)"
    ]
  }
}
```

## Plugins in a running engine
With a `[plugins]` section the engine adds the `plugins` module, and every enabled plugin loads when the engine starts. Agents and the editor use the `plugin.*` methods (MCP tools `plugin_list`, `plugin_enable`, …):
- `plugin.list`: each plugin's version, module kinds, whether it is enabled and loaded (and why not), its approval state and grants, and the methods, components, systems, importers and gen providers it adds.
- `plugin.enable {"id": "acme.hello"}` is **live**: the plugin loads, its methods become tools at once (MCP clients get `tools/list_changed`), its components register, and its systems run from the next `sim.play`. It writes `concordia.toml` as one undo step (`txn.undo` disables it again), so a scene must be open. A native plugin must be approved first; enabling an unapproved one is refused with the `approve` line.
- `plugin.disable {"id": …}` follows Unreal: the plugin's tools go at once; its components already in the open scene stay typed until the next `scene.open`, which keeps them as read-only opaque components (saved byte for byte). It is refused while a play world exists, naming the entities that hold the plugin's components: `sim.stop` first.
- `plugin.reload {"id": …}` swaps in a plugin's current build (hot reload). A native library must be approved again first; a plugin linked into the binary can't reload (rebuild it).
- `plugin.check` runs `concordia plugin check`'s checks, warns about plugin tool definitions over 2k tokens, and lists **missing plugins**: plugins whose components the open scene keeps opaque, with the component names and how many entities hold them. `plugin.enable` (or `concordia plugin add`) brings them back: enabling is live, so the open scene's opaque values become typed at once. A value that no longer fits the plugin's type stays opaque and read-only until you fix it in the scene file and open the scene again.

Plugin edits are attributed to `plugin:<id>` in the journal. An MCP server attached to the editor's engine sees the plugin tools too.

Native plugins load through the approval gate (or from the binary, when linked in); WASM plugins load sandboxed with the grants `evolve.lock` records, and a call outside them fails with `capability_denied` (−32020) and the `concordia plugin grant` line to run. A WASM or process plugin's gen provider ids and importer extensions must be its own: enabling one that the engine or another plugin already serves (`texture`, `sfx`, another plugin's id, an extension a built-in importer reads) is refused with `NotPermitted`, naming both owners, and nothing of it is enabled. Only the engine's linked first-party plugins replace built-ins (see "First-party plugins"). A gen provider reports the output version its `GenDesc` declares (`version`), or else its plugin's major version, so rebuilding a plugin never invalidates `gen.restore`.

### Plugin roles and skills in Agent Studio
A plugin may ship Studio roles and skills. They never join the team by themselves: the admin lists them in `studio/team.toml`, then runs `concordia studio sync`:

```toml
[plugins."acme.hello"]
roles = ["greeter"]    # synced as .claude/agents/plugin-acme-hello-greeter.md
skills = ["greeting"]  # synced as .claude/skills/plugin-acme-hello-greeting/SKILL.md
```

A plugin role names each engine tool explicitly (no `*` patterns), and default roles never gain a plugin's tools.

## WASM plugins
A WASM plugin is a WebAssembly component of the world `concordia:evolve/plugin@0.1.0` (`wit/concordia-evolve/world.wit`, ADR-0144). It is sandboxed: nothing is granted by default, every call runs in a fresh instance with a fuel budget, and its systems follow the gameplay determinism rules (simulated clocks, the engine-seeded `SimRng`, NaN canonicalisation).

### Write one
`examples/plugins/hello-wasm` is the reference. A plugin crate is a `cdylib` + `rlib` depending on `concordia-evolve-api` with the `wasm` feature:

```rust
use concordia_evolve_api::wasm::{RunCtx, WasmPlugin, describe_type, processor};
use concordia_evolve_api::{MethodDesc, Phase, Plugin, RegisterError, Registrar, export_plugin};

#[derive(Default)]
struct Hello;

impl Plugin for Hello {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.component(describe_type::<Counter>())?;                       // "acme.hello.Counter"
        r.system(processor("acme.hello.count", Phase::PostPhysics).writes::<Counter>().build())?;
        r.method(MethodDesc::new("spawn", "Spawns a counter.").mutating(), |params, host| {
            host.invoke("entity.spawn", serde_json::json!({"components": {}}))
        })
    }

    fn run(&self, processor: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let mut counters: Vec<Counter> = ctx.read()?;
        counters.iter_mut().for_each(|c| c.count += 1);
        ctx.write(&counters)
    }
}

impl WasmPlugin for Hello {}

export_plugin!(Hello);
```

- `Plugin::register` declares everything (names are `<plugin-id>.<Item>`; methods `<id-last-segment>.<verb>`).
- `Plugin::run` holds the systems' bodies (shared with native plugins); `WasmPlugin` adds `import_asset` (importers) and `generate` (gen providers). Each defaults to `unsupported: this plugin does not provide <export>`, so write only what the plugin provides. Method bodies are the handlers given to `Registrar::method`; they reach the engine through `HostApi::invoke`.
- Build with `cargo build --target wasm32-wasip2 --release` (the repo's own plugins build in `just wasm`), and point the `[[module]]` (`kind = "wasm"`) `path` at the `.wasm`.

### Capabilities
Declare what the plugin needs in `evolve.toml`'s `[capabilities]`; a user grants it (or less) with `concordia plugin grant <id> <capability>[=<scope>]`, recorded in `evolve.lock` (ADR-0141). Grants can only narrow a declaration.

| Capability | Scope | What it allows | Without it |
|---|---|---|---|
| `api.read` | method globs (`"scene.*"`, `"entity.get"`) or `true` | pure queries matching a glob, through `api-invoke`: methods marked `PURE` (`scene.info`, `scene.text`, `entity.get`, `component.get`, `query.run`, `schema.get`, `txn.history`, …), which change nothing | −32020 `CapabilityDenied` |
| `api.mutate` | method globs or `true` | every other method matching a glob: edits run as `plugin:<id>` through the command log (undoable, journaled), and side effects such as `scene.save`, `scene.open`, `session.open` and `sim.*` need it too. An unknown method, and any plugin's method, counts as not pure | −32020 |
| `fs.read` | project-relative directories (`"assets/hello/**"`); `true` can be declared but not granted | read-only WASI preopens of those directories, at the same relative paths | the paths don't exist for the plugin |
| `fs.write` | project-relative directories; `true` can be declared but not granted | read-write preopens | the paths don't exist or are read-only |
| `assets.import` | importer names or `true` | the `asset.import` method, and serving as the named importers | −32020 |
| `net` | hosts or `true` | nothing in M6: it is declared only, never grantable, and the sandbox has no network | refused at grant time |

- A glob's `*` matches any run of characters; a directory covers everything below it, and `*` in a directory is allowed only as a trailing `/**`. Nothing outside the project is reachable, even through a symlink, and neither are the project root and its trust paths (see `grant`).
- A denial names the exact grant: `plugin concordia.hello-wasm was not granted api.mutate=entity.spawn`, with `concordia plugin grant concordia.hello-wasm api.mutate=entity.spawn` first in the error's `suggestions`.
- A plugin can't pick its actor: the host sets `actor` to `plugin:<id>` on every mutating call and strips it from reads.
- A method that isn't declared `mutating()` can't make a mutating call, whatever the plugin was granted: agents, role gates and other plugins trust that declaration. The call fails with `NotPermitted`.
- A plugin method called inside your open transaction (`txn.begin`) adds its edits to it: the journal records them as `plugin:<id>`, and undoing the transaction undoes them with your own edits.
- Fuel (`WasmConfig::fuel`, 10M instructions per call plus 50k per batch row for systems) stops a runaway plugin with `out of fuel: the plugin call used its whole fuel budget`; the capability check runs in the host and costs the guest no fuel.

### World versions
The host loads components built against its own world minor version and the previous one (N-1). An older component fails to load with an error naming both versions; rebuild it against the current `concordia-evolve-api`.

## Native plugins

### The crate
A native plugin is a Rust crate that links `concordia-evolve-api` (and the guest SDK, `concordia-script-guest`, for its types and systems). See `examples/plugins/hello-native/`.

```toml
[lib]
crate-type = ["rlib", "cdylib"]

[features]
dylib = []   # export the native C ABI from the cdylib
```

```rust
#[derive(Default)]
pub struct HelloNative;

impl Plugin for HelloNative {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.component(describe_type::<Greeter>())?;                       // concordia.hello-native.Greeter
        r.system(processor(COUNT, Phase::PostPhysics).writes::<Greeter>().build())?;
        r.method(MethodDesc::new("greet", "Spawns a Greeter.").mutating().params::<GreetParams>(), greet)
    }

    fn run(&self, system: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match system {
            COUNT => count(ctx),
            other => Err(format!("no system {other}")),
        }
    }
}

export_plugin!(HelloNative, "concordia.hello-native");
```

- `register` declares everything; names are namespaced by the plugin id (components and systems `<id>.<Name>`, methods `<id-last-segment>.<verb>`).
- `run` is the systems' bodies, as a script module's `run`: read and write columns through the `RunCtx`. Keep no state between runs; the host's source check refuses mutable statics in `src/`.
- A method gets its params as JSON and reaches the engine only through `HostApi::invoke`. Its edits are recorded as `plugin:<id>`.
- `export_plugin!(T, "<id>")` gives the static-link entry `plugin()`, `PLUGIN_ID` and, under the crate's `dylib` feature, the C exports. A dylib needs the id: the one-argument form refuses the `dylib` feature.

### Build, approve, load
1. `concordia plugin build <id>` runs `cargo build -p <crate> --features dylib` and copies the library to the manifest's native module `path` (the platform's extension added when the path names none), e.g. `build/hello_native.so`.
2. `concordia plugin approve <id>` records your approval of the plugin directory's exact BLAKE3 hash (not `target/` or `.git/`) and of the built library's own hash (`library_hash`), wherever the module path points. The host hashes the copy it is about to load, so only the approved bytes run.
3. The host refuses a plugin whose current hash isn't approved, with `NotPermitted` and the suggestion `concordia plugin approve <id>`, and loads nothing. **Any change, a rebuild included, needs a new approval.**

### Hot reload
A reload loads the new build (approved again), migrates changed component layouts through reflection (all or nothing; ADR-0061) and runs the new systems from the next tick. If its methods changed, they are re-registered and MCP clients get `tools/list_changed`. A reload may not rename or remove systems or types (that needs a new play session).

### Panics
A panic in `register`, a system or a method never crosses the ABI: a load fails with the panic's message, a system is disabled and reported as a fault (the rest keeps running), and a method returns `ScriptFailed` with the message.

### Shipping
A shipping build links enabled native plugins statically (`NativeHost::link(id, plugin())`, the `ModuleSource::Linked` path). The same code runs either way, so static and dylib builds give identical world hashes.

## First-party plugins
The engine links some of its own features as plugins, and `concordia new` enables them:

| Plugin | What it adds | Crate |
|---|---|---|
| `concordia.obj` | the Wavefront OBJ importer (`.obj` with `.mtl` materials and textures) | `concordia-plugin-obj` (wraps `concordia-import-obj`) |
| `concordia.sfx` | the procedural sound-effect generator (`gen.run` with `provider: "sfx"`) | `concordia-plugin-sfx` (wraps `concordia-gen`'s Sfx provider) |

- **In a new project** each one has its manifest in `plugins/<id>/evolve.toml`, a `[plugins]` entry and a lock entry approved by `engine:first-party`. The engine binary contains the code, so there is no library to build or approve. `concordia plugin list` shows them as approved, and `check` accepts them while the folder holds the engine's own manifest. If you edit the folder, it no longer matches the pinned hash and is reported as unapproved. Restore its `evolve.toml`, or review the change and approve it yourself with `concordia plugin approve <id>`.
- **Turning one off:** `concordia plugin remove concordia.obj`, `enabled = false` in its `[plugins]` entry, or live with the `plugin.disable` method (undoable). OBJ files still import, through the engine's built-in OBJ importer. With the plugin on, its importer is used instead. Both are the same importer with the same name and version, so sidecars (`importer: "obj"`), import keys and provenance (ADR-0122) don't change, and nothing re-imports when you toggle it. `concordia.sfx` works the same way: off, `gen` serves its built-in `sfx` provider; on, the plugin's, with the same bytes, `info`, version and provenance.
- **Only the engine can approve as `engine:first-party`,** and only for its own ids at their pinned hashes. The same line in the lock for any other plugin is no approval: `check` fails and the plugin isn't loaded until you approve it.
- **Projects without `[plugins]`** (made before M6, or with `--minimal`) use the built-in importers exactly as before.

## Process plugins
A process module is an out-of-process gen provider: a program that `gen.run` starts for each request. It is how you plug in a local model, a tool of your own or anything not written in Rust or WASM. It runs through the same runner as the M3 `[[gen.plugin]]` entries.

```toml
[[module]]
kind = "process"
path = "bin/provider.py"           # the script or executable, inside the plugin (not target/ or .git/)
targets = ["tool", "editor"]
launcher = ["python3", "-I"]       # optional: the command on PATH that runs `path`; leave it out to run `path` itself
args = []                          # optional: arguments after `path`
timeout_s = 300                    # optional (default 300)
gen = { id = "my-images", kind = "texture", extensions = ["png"] }
```

- **The protocol:** the program gets `{"request": …, "seed": …, "out": "<file>"}` as JSON on stdin. It writes its file to `out` and may print `{"info": …}` on stdout. A non-zero exit fails the run, and the error names the plugin, its provider, the exit code and the last lines of stderr. The program is stopped, with its whole process group, after `timeout_s`.
- **Approval:** a process runs with your privileges, so like a native plugin it needs `concordia plugin approve <id>` of the plugin's exact content hash, which covers the script or executable. Change it and it isn't run until you approve it again. A `launcher` (such as `python3`) is treated as your own installed tool and isn't hashed, so it must be a command on `PATH`, not a path, and its arguments can't name files outside the plugin or in `target/` or `.git/`. See ADR-0141.
- **Where it runs:** in the plugin's folder. When the run ends, everything the program started is stopped too; a background process that keeps the output open counts against `timeout_s`.
- **Credentials** stay in the program's own environment, never in project files. No process plugin may require an LLM API key.
- **Legacy `[[gen.plugin]]`:** entries in `concordia.toml` still work exactly as before and stay unapproved (you wrote them yourself). `gen` logs one line suggesting you move them into a plugin's `evolve.toml` as a process module.

## Differences from other engines
Where engines differ, Evolve follows **Unreal's plugin model** (from Epic's public documentation):
- **Matched with Unreal:** a descriptor per plugin (`evolve.toml` is the `.uplugin`), modules with a type (`targets` `runtime|editor|tool` are Runtime, Editor and Program), per-project enablement in the project file (`[plugins]` in `concordia.toml`, as the `.uproject`'s `Plugins`), plugin dependencies enabled first, disable that takes effect when the scene reloads, editor templates ("New Plugin") and packaging ("Package Plugin"), and OBJ import shipped as a first-party plugin enabled by default.
- **Deliberately different (ADR-0141, ADR-0143):** enabling is **live** (Unreal needs an editor restart), dependency versions are semver ranges, native code needs a human's approval of its hash, WASM plugins are sandboxed with scoped capabilities, every plugin edit is journaled as `plugin:<id>`, and a missing plugin's components are kept byte for byte as opaque components (ADR-0142) instead of being dropped.
- **Godot:** GDExtension is the closest to a native module (a C entry table the engine loads), with no approval or sandbox; EditorPlugin is editor-only and deferred here (decision D1). A missing GDExtension class loads as `MissingNode`/`MissingResource` and keeps its properties, as our opaque components do.
- **Bevy:** `Plugin::build` is a compile-time Rust trait, our static-link path; Bevy has no runtime plugins, sandbox or lockfile, and its scene loader refuses unregistered types.
