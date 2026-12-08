//! `concordia plugin new|add|remove|list|check|build|package|approve|grant|revoke`: parses and
//! prints; the work is `concordia-evolve`'s `PluginProject` (M6 6.6a), `build_plugin` (6.3, 6.6b),
//! `new_plugin` and `package_plugin` (6.6b). Approval and grants are human acts and exist only
//! here: no Engine API method or MCP tool calls them (D3).

use std::path::{Path, PathBuf};

use concordia_command::{Actor, ActorKind};
use concordia_evolve::{
    AddReport, ApprovalState, Capabilities, Capability, GitRev, ModuleKind, NewPlugin, PluginCheck,
    PluginDir, PluginId, PluginProject, PluginRow, PluginSource, Problem, Scope, Severity, Verdict,
    check_project_with, grant_line, parse_grant, rfc3339_utc,
};
use serde_json::json;

use super::confirm::Confirmer;
use crate::Failure;

/// `concordia plugin` arguments.
#[derive(Debug, clap::Args)]
pub(crate) struct Args {
    /// Project root.
    #[arg(long, default_value = ".", global = true)]
    project: PathBuf,
    #[command(subcommand)]
    command: PluginCommand,
}

/// The plugin kinds `concordia plugin new` has a template for.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum TemplateKind {
    /// A trusted native library (loads once a human approves it).
    Native,
    /// A sandboxed WebAssembly component (gets capabilities a human grants).
    Wasm,
}

#[derive(Debug, clap::Subcommand)]
enum PluginCommand {
    /// Generate a plugin from the template: evolve.toml, Cargo.toml, src/lib.rs, tests and AGENTS.md.
    New {
        /// Plugin id, `vendor.name`.
        id: String,
        /// The kind of module.
        #[arg(long, value_enum)]
        kind: TemplateKind,
        /// Where to write it (default: `<project>/plugins/<id>`); must be absent or empty.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Concordia's source checkout, for its path dependencies (default: $CONCORDIA_ENGINE_SRC, else the checkout this binary was built from).
        #[arg(long)]
        engine: Option<PathBuf>,
    },
    /// Add a plugin from a folder, or a git repository at a pinned revision; locks it with nothing approved or granted.
    Add {
        /// The plugin folder, or a git URL with --rev.
        source: String,
        /// The full 40-hex commit to pin a git source at.
        #[arg(long)]
        rev: Option<String>,
        /// Why the project accepts a licence outside the permissive policy.
        #[arg(long)]
        license_override: Option<String>,
    },
    /// Remove a plugin from concordia.toml and evolve.lock (its files stay); refused while others depend on it.
    Remove {
        /// Plugin id.
        id: String,
    },
    /// List the project's plugins: version, source, enabled, approval and grants.
    List {
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Check manifests, names, licences, grants and the lock; exits 1 on errors.
    Check {
        /// Only this plugin.
        id: Option<String>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Build a plugin's modules into its manifest's module paths: native with `--features dylib`, WASM for `wasm32-wasip2` in release.
    Build {
        /// Plugin id.
        id: String,
        /// Cargo's output folder (default: the plugin's `target/`, which the content hash skips).
        #[arg(long)]
        target_dir: Option<PathBuf>,
    },
    /// Package a plugin folder as a reproducible archive (ustar, fixed metadata) and print its content hash.
    Package {
        /// The plugin folder.
        dir: PathBuf,
        /// The archive to write (default: `<dir>/target/package/<id>-<version>.tar`).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Approve a plugin's current content (its native modules load only then). Human only; the approver is your git user.name, else $USER.
    Approve {
        /// Plugin id.
        id: String,
    },
    /// Grant a WASM plugin a capability: `<capability>[=<item>,…]` (default: what it declares). Human only; `net` cannot be granted.
    Grant {
        /// Plugin id.
        id: String,
        /// e.g. fs.read=assets or api.read.
        capability: String,
    },
    /// Take back a capability, or some of its items: `<capability>[=<item>,…]`.
    Revoke {
        /// Plugin id.
        id: String,
        /// e.g. fs.read=assets or api.read.
        capability: String,
    },
}

pub(crate) fn run(args: &Args) -> Result<(), Failure> {
    let root = args.project.as_path();
    match &args.command {
        PluginCommand::New {
            id,
            kind,
            dir,
            engine,
        } => new(root, id, *kind, dir.as_deref(), engine.as_deref()),
        PluginCommand::Package { dir, out, json } => package(dir, out.as_deref(), *json),
        PluginCommand::Add {
            source,
            rev,
            license_override,
        } => add(root, source, rev.as_deref(), license_override.clone()),
        PluginCommand::Remove { id } => edit(root, |p| {
            let id = plugin_id(id)?;
            p.remove(&id).map_err(fail)?;
            Ok(format!("removed {id} (its files stay where they are)"))
        }),
        PluginCommand::List { json } => list(root, *json),
        PluginCommand::Check { id, json } => check(root, id.as_deref(), *json),
        PluginCommand::Build { id, target_dir } => build(root, id, target_dir.as_deref()),
        PluginCommand::Approve { id } => approve(root, id),
        PluginCommand::Grant { id, capability } => confirmed(root, "grant", id, |p, id| {
            let (capability, scope) = parse_grant(capability).map_err(fail)?;
            let report = p.grant(id, capability, scope).map_err(fail)?;
            let text = report.scope.cli_text();
            let mut message = vec![format!("granted: {id} {capability} = {text}")];
            message.extend(dropped_grants(id, report.grants_dropped.as_ref()));
            Ok(Change {
                details: vec![format!(
                    "grant:        {capability} = {text} (after this grant)"
                )],
                message: message.join("\n"),
            })
        }),
        PluginCommand::Revoke { id, capability } => confirmed(root, "revoke", id, |p, id| {
            let (capability, scope) = parse_grant(capability).map_err(fail)?;
            let left = p.revoke(id, capability, scope).map_err(fail)?;
            let remains = left
                .as_ref()
                .map_or_else(|| "nothing".to_owned(), Scope::cli_text);
            Ok(Change {
                details: vec![format!("revoke:       {capability} ({remains} remains)")],
                message: match left {
                    Some(_) => format!("revoked: {id} {capability} = {remains} remains"),
                    None => format!("revoked: {id} has no {capability} grant"),
                },
            })
        }),
    }
}

/// A human-only change, made in memory: what to show before confirming, and what to print after.
struct Change {
    /// Lines shown under the plugin's id, source and hash.
    details: Vec<String>,
    /// Printed once saved.
    message: String,
}

/// Runs a human-only verb: refuses at once unless a human can confirm, makes `change` in
/// memory, shows it, and saves only once the human confirms (review fix S2, ADR-0141).
fn confirmed(
    root: &Path,
    verb: &str,
    id: &str,
    change: impl FnOnce(&mut PluginProject, &PluginId) -> Result<Change, Failure>,
) -> Result<(), Failure> {
    let confirmer = Confirmer::detect(root, verb)?;
    let id = plugin_id(id)?;
    let mut project = open(root)?;
    let change = change(&mut project, &id)?;
    let mut summary = vec![format!("{verb} plugin {id}")];
    if let Some(entry) = project.lock().get(&id) {
        summary.push(format!("source:       {}", source_text(&entry.source)));
        summary.push(format!("content hash: {}", entry.hash));
    }
    summary.extend(change.details);
    confirmer.confirm(verb, &id, &summary.join("\n"))?;
    project.save().map_err(fail)?;
    println!("{}", change.message);
    Ok(())
}

/// The project at `root`, as this engine (with its first-party plugins) sees it.
fn open(root: &Path) -> Result<PluginProject, Failure> {
    let first_party = concordia_app::first_party().map_err(fail)?;
    Ok(PluginProject::open(root)
        .map_err(fail)?
        .with_first_party(first_party))
}

/// Opens the project, applies `change`, saves, and prints its message.
fn edit(
    root: &Path,
    change: impl FnOnce(&mut PluginProject) -> Result<String, Failure>,
) -> Result<(), Failure> {
    let mut project = open(root)?;
    let message = change(&mut project)?;
    project.save().map_err(fail)?;
    println!("{message}");
    Ok(())
}

fn add(
    root: &Path,
    source: &str,
    rev: Option<&str>,
    license_override: Option<String>,
) -> Result<(), Failure> {
    edit(root, |project| {
        let source = match rev {
            Some(rev) => PluginSource::Git {
                url: source.to_owned(),
                rev: GitRev::new(rev).map_err(fail)?,
            },
            None => project.path_source(Path::new(source)).map_err(fail)?,
        };
        let report = project.add(source, license_override).map_err(fail)?;
        Ok(describe_add(&report))
    })
}

/// What `add` did, and what a human must do next (approve native modules, grant WASM ones).
fn describe_add(report: &AddReport) -> String {
    let info = &report.manifest.plugin;
    let id = &info.id;
    let verb = if report.replaced { "updated" } else { "added" };
    let mut lines = vec![format!(
        "{verb} {id} {} ({})",
        info.version,
        source_text(&report.source)
    )];
    let kinds: Vec<ModuleKind> = report.manifest.modules.iter().map(|m| m.kind).collect();
    if kinds.contains(&ModuleKind::Native) {
        lines.push(match report.verdict {
            Verdict::Approved => format!("{id}'s native modules are approved for this content"),
            Verdict::NeedsApproval { .. } => format!(
                "{id} has native modules: they load only after a human reviews its code and runs\n  concordia plugin approve {id}"
            ),
        });
    }
    if kinds.contains(&ModuleKind::Wasm) {
        lines.extend(wasm_capabilities(report));
    }
    lines.extend(dropped_grants(id, report.grants_dropped.as_ref()));
    lines.join("\n")
}

/// The notice for grants dropped because the plugin's content changed, with the lines that
/// grant them again.
fn dropped_grants(id: &PluginId, dropped: Option<&Capabilities>) -> Vec<String> {
    let Some(dropped) = dropped else {
        return Vec::new();
    };
    let mut lines = vec![format!(
        "grants dropped: {id}'s content changed since they were granted; review it, then re-grant with:"
    )];
    for capability in Capability::ALL {
        if let Some(scope) = dropped.get(capability) {
            lines.push(format!("  {}", grant_line(id, capability, scope)));
        }
    }
    lines
}

/// The declared capabilities of a WASM plugin, as the grant lines a human may run.
fn wasm_capabilities(report: &AddReport) -> Vec<String> {
    let id = &report.manifest.plugin.id;
    let declared = &report.manifest.capabilities;
    if declared.is_empty() {
        return vec![format!("{id}'s WASM modules declare no capabilities")];
    }
    let mut lines = vec![format!(
        "{id}'s WASM modules get no capabilities until a human grants them; it declares:"
    )];
    for capability in Capability::ALL {
        let Some(scope) = declared.get(capability) else {
            continue;
        };
        lines.push(if capability.grantable() {
            format!("  {}", grant_line(id, capability, scope))
        } else {
            format!(
                "  ({capability} = {scope}: declared only; it cannot be granted in this version)"
            )
        });
    }
    lines
}

fn list(root: &Path, as_json: bool) -> Result<(), Failure> {
    let rows = open(root)?.list();
    if as_json {
        return print_json(&json!({ "plugins": rows }));
    }
    if rows.is_empty() {
        println!("no plugins; add one with `concordia plugin add <path>`");
        return Ok(());
    }
    println!("ID\tVERSION\tSOURCE\tENABLED\tAPPROVAL\tGRANTS");
    for row in &rows {
        println!("{}", row_text(row));
    }
    Ok(())
}

fn row_text(row: &PluginRow) -> String {
    let approval = match (row.approval, row.reason) {
        (ApprovalState::Approved, _) => "approved".to_owned(),
        (ApprovalState::NeedsApproval, Some(reason)) => {
            format!("needs approval ({})", reason.replace('_', " "))
        }
        (ApprovalState::NeedsApproval, None) => "needs approval".to_owned(),
        (ApprovalState::NotRequired, _) => "not required".to_owned(),
        (ApprovalState::Unknown, _) => "unknown (cannot read the plugin)".to_owned(),
    };
    let grants: Vec<String> = row
        .grants
        .iter()
        .map(|(name, scope)| match scope {
            Scope::All => (*name).to_owned(),
            Scope::Only(_) => format!("{name}={}", scope.cli_text()),
        })
        .collect();
    format!(
        "{}\t{}\t{}\t{}\t{approval}\t{}",
        row.id,
        row.version.as_deref().unwrap_or("-"),
        source_text(&row.source),
        if row.enabled { "yes" } else { "no" },
        if grants.is_empty() {
            "-".to_owned()
        } else {
            grants.join(" ")
        },
    )
}

fn source_text(source: &PluginSource) -> String {
    match source {
        PluginSource::Path(path) => path.clone(),
        PluginSource::Git { url, rev } => format!("{url}@{rev}"),
    }
}

/// Checks added by later steps; 6.5b adds the D5 tool-size warning here, once methods load.
fn extra_checks() -> Vec<Box<dyn PluginCheck>> {
    Vec::new()
}

fn check(root: &Path, id: Option<&str>, as_json: bool) -> Result<(), Failure> {
    let only = id.map(plugin_id).transpose()?;
    let extra = extra_checks();
    let extra: Vec<&dyn PluginCheck> = extra.iter().map(Box::as_ref).collect();
    let first_party = concordia_app::first_party().map_err(fail)?;
    let problems = check_project_with(root, only.as_ref(), &extra, &first_party).map_err(fail)?;
    let errors = problems
        .iter()
        .filter(|p| p.severity == Severity::Error)
        .count();
    if as_json {
        print_json(&json!({ "ok": errors == 0, "problems": problems }))?;
    } else {
        print_problems(&problems, errors);
    }
    if errors > 0 {
        return Err(Failure {
            code: 1,
            message: String::new(),
        });
    }
    Ok(())
}

fn print_problems(problems: &[Problem], errors: usize) {
    for p in problems {
        let severity = match p.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        let kind = serde_json::to_value(p.kind).unwrap_or_default();
        let plugin = p.plugin.as_ref().map_or("project", PluginId::as_str);
        println!(
            "{severity}[{}] {plugin}: {}",
            kind.as_str().unwrap_or_default(),
            p.message
        );
        println!("  help: {}", p.suggestion);
    }
    if problems.is_empty() {
        println!("no problems");
    } else {
        println!("{errors} error(s), {} warning(s)", problems.len() - errors);
    }
}

/// Builds `id`'s modules where its manifest says; the new files change its content hash.
fn build(root: &Path, id: &str, target_dir: Option<&Path>) -> Result<(), Failure> {
    let id = plugin_id(id)?;
    let project = PluginProject::open(root).map_err(fail)?;
    let dir = project.dir_of(&id).map_err(fail)?;
    let dir = std::path::absolute(&dir).map_err(fail)?;
    let plugin = PluginDir::open(&dir).map_err(fail)?;
    let target = target_dir.map_or_else(|| dir.join("target"), Path::to_path_buf);
    let built = concordia_evolve::build_plugin(&plugin, &target).map_err(fail)?;
    for (kind, file) in &built {
        println!("built {id} ({}): {}", kind_name(*kind), file.display());
    }
    if built.iter().any(|(kind, _)| *kind == ModuleKind::Native) {
        println!("its content hash changed; review it, then run\n  concordia plugin approve {id}");
    } else {
        let source = project
            .plugins()
            .get(&id)
            .map_or_else(|| "<its folder>".to_owned(), |e| source_text(&e.source));
        println!(
            "its content hash changed; re-lock it (grants are kept) with\n  concordia plugin add {source}"
        );
    }
    Ok(())
}

fn kind_name(kind: ModuleKind) -> &'static str {
    match kind {
        ModuleKind::Native => "native",
        ModuleKind::Wasm => "wasm",
        ModuleKind::Process => "process",
    }
}

/// `concordia plugin new`: validates the id, then writes the template.
fn new(
    root: &Path,
    id: &str,
    kind: TemplateKind,
    dir: Option<&Path>,
    engine: Option<&Path>,
) -> Result<(), Failure> {
    let id = concordia_evolve::parse_new_id(id).map_err(fail)?;
    let dir = dir.map_or_else(|| root.join("plugins").join(id.as_str()), Path::to_path_buf);
    let engine = engine_checkout(engine)?;
    let kind = match kind {
        TemplateKind::Native => ModuleKind::Native,
        TemplateKind::Wasm => ModuleKind::Wasm,
    };
    concordia_evolve::new_plugin(NewPlugin {
        id: &id,
        kind,
        dir: &dir,
        engine: &engine,
    })
    .map_err(fail)?;
    let shown = concordia_evolve::project_relative(
        &std::path::absolute(root).map_err(fail)?,
        &std::path::absolute(&dir).map_err(fail)?,
    )
    .unwrap_or_else(|_| dir.display().to_string());
    println!(
        "created {id} ({}) in {shown}\nnext: read its AGENTS.md, run `cargo test` there, then\n  concordia plugin check {id}   (after `concordia plugin add {shown}`)\n  concordia plugin build {id}",
        kind_name(kind)
    );
    Ok(())
}

/// The engine checkout for path dependencies: the flag, `$CONCORDIA_ENGINE_SRC`, or the
/// checkout this binary was built from.
fn engine_checkout(flag: Option<&Path>) -> Result<PathBuf, Failure> {
    if let Some(path) = flag {
        return Ok(path.to_path_buf());
    }
    if let Some(path) = std::env::var_os("CONCORDIA_ENGINE_SRC") {
        return Ok(PathBuf::from(path));
    }
    let built_from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::path::absolute(built_from).map_err(fail)
}

/// `concordia plugin package`: writes the archive and prints its content hash.
fn package(dir: &Path, out: Option<&Path>, as_json: bool) -> Result<(), Failure> {
    let dir = std::path::absolute(dir).map_err(fail)?;
    let package = concordia_evolve::package_plugin(&dir).map_err(fail)?;
    let out = match out {
        Some(out) => std::path::absolute(out).map_err(fail)?,
        None => concordia_evolve::default_package_path(&dir, &package),
    };
    if concordia_evolve::inside_content(&dir, &out) {
        return Err(Failure::usage(format!(
            "{} is inside the plugin, so writing it would change the content it archives; write it under target/ or outside the plugin",
            out.display()
        )));
    }
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    std::fs::write(&out, &package.bytes).map_err(fail)?;
    if as_json {
        return print_json(&json!({
            "path": out,
            "hash": package.hash,
            "files": package.files,
        }));
    }
    println!(
        "packaged {} ({} files) into {}\ncontent hash {} (what `concordia plugin approve` records)",
        package.name,
        package.files.len(),
        out.display(),
        package.hash
    );
    Ok(())
}

fn approve(root: &Path, id: &str) -> Result<(), Failure> {
    let by = approver(root)?;
    let at = rfc3339_utc(unix_now());
    confirmed(root, "approve", id, |project, id| {
        let hash = project.approve(id, &by, &at).map_err(fail)?;
        let library = project
            .lock()
            .get(id)
            .and_then(|e| e.approved.as_ref())
            .and_then(|a| a.library_hash.clone());
        let mut details = vec![format!("approver:     {by}")];
        details.extend(library.iter().map(|l| format!("library hash: {l}")));
        Ok(Change {
            details,
            message: match library {
                Some(library) => format!("approved {id} as {by}: {hash}, library {library}"),
                None => format!("approved {id} as {by}: {hash}"),
            },
        })
    })
}

/// The human approving: `human:<git user.name, slugged>`, else `human:<$USER>`. Never a flag,
/// so no caller can name another actor kind.
fn approver(root: &Path) -> Result<String, Failure> {
    let raw = git_user_name(root)
        .or_else(|| std::env::var("USER").ok())
        .or_else(|| std::env::var("USERNAME").ok())
        .unwrap_or_default();
    let name = slug(&raw);
    let actor = Actor::new(ActorKind::Human, &name, None).map_err(|e| {
        Failure::usage(format!(
            "cannot tell who is approving ({e}); set `git config user.name`"
        ))
    })?;
    Ok(actor.to_string())
}

fn git_user_name(root: &Path) -> Option<String> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["config", "user.name"])
        .output()
        .ok()?;
    let name = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !name.is_empty()).then_some(name)
}

/// Lowercase ASCII letters and digits, with every other run of characters as one `-`.
fn slug(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(64);
    out.trim_end_matches('-').to_owned()
}

/// Seconds since the Unix epoch (approval times).
pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn plugin_id(text: &str) -> Result<PluginId, Failure> {
    PluginId::new(text).map_err(fail)
}

fn print_json(value: &serde_json::Value) -> Result<(), Failure> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| Failure::usage(format!("cannot print JSON: {e}")))?;
    println!("{text}");
    Ok(())
}

fn fail(error: impl std::fmt::Display) -> Failure {
    Failure::usage(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::slug;

    #[test]
    fn slug_lowercases_and_joins_with_dashes() {
        assert_eq!(slug("Test Person"), "test-person");
        assert_eq!(slug("Some_User"), "some-user");
        assert_eq!(slug("  Zoë  O'Brien "), "zo-o-brien");
        assert_eq!(slug("..."), "");
        assert_eq!(slug(&"a".repeat(80)).len(), 64);
    }
}
