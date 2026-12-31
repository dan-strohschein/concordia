//! A game's own player (M19 19.5, ADR-0400 D2): a game with native modules or plugins gets a
//! player binary that links them (ADR-0061's static path), built with the user's cargo from a
//! small generated crate under `<project>/.concordia/player`. Any other game ships the stock
//! player and needs no Rust.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use concordia_evolve::ModuleKind;
use concordia_scripting::{
    ScriptKind, ScriptsConfig, cargo_program, error_tail, module_name, native_fingerprint,
};

use crate::code::CodeIndex;
use crate::error::{PackageError, io};
use crate::notices::{generate_notices, write_player_notices};
use crate::plugins::Plugins;
use crate::program::Program;
use crate::stock::StockPlayer;

/// Where the generated crate, and its cargo output, go in the project: a folder per program.
const CRATE_DIR: &str = ".concordia";
const TARGET_DIR: &str = ".concordia/build";
/// The generated crate's package name.
const PLAYER_PACKAGE: &str = "concordia-game-player";
/// Pins the engine's toolchain.
const TOOLCHAIN_FILE: &str = "rust-toolchain.toml";
/// The hidden player flag that prints its linked modules' descriptions.
const DESCRIBE_FLAG: &str = "--describe-code";
/// Names the engine checkout, as `concordia plugin new` reads it.
const ENGINE_ENV: &str = "CONCORDIA_ENGINE_SRC";

/// How a game's own player is built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerBuild {
    /// The engine's source checkout (`None`: `$CONCORDIA_ENGINE_SRC`, else the one this packager
    /// was built from).
    pub engine: Option<PathBuf>,
    /// Cargo's output folder (`None`: `.concordia/build/player` in the project).
    pub target_dir: Option<PathBuf>,
    /// An optimized build.
    pub release: bool,
    /// With the Engine API on localhost (the player's `dev` feature, ADR-0400 D8).
    pub dev: bool,
}

impl Default for PlayerBuild {
    fn default() -> Self {
        Self {
            engine: None,
            target_dir: None,
            release: true,
            dev: false,
        }
    }
}

/// Where a game's native code comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeCode {
    /// Build a player that links it, when the game has any.
    Build(PlayerBuild),
    /// The player given already links it; these are its modules' descriptions (JSON) by
    /// `[[scripts.module]] path`, as its `--describe-code` prints them.
    Linked(BTreeMap<String, String>),
}

impl Default for NativeCode {
    fn default() -> Self {
        Self::Build(PlayerBuild::default())
    }
}

/// The player binary a game ships, and the native code it links.
pub(crate) struct GamePlayer {
    pub(crate) binary: PathBuf,
    pub(crate) index: CodeIndex,
}

/// A native module or plugin to link.
#[derive(Debug, Clone, PartialEq, Eq)]
struct NativeCrate {
    /// `[package] name`.
    package: String,
    /// The crate's folder.
    dir: PathBuf,
    /// What names it: the manifest path, or the plugin id.
    key: String,
    plugin: bool,
}

/// The player for the game at `root`: `stock` when the game has no native code, else one that
/// links it.
pub(crate) fn game_player(
    root: &Path,
    scripts: Option<&ScriptsConfig>,
    plugins: &Plugins,
    stock: &StockPlayer,
    native: &NativeCode,
    program: Program,
) -> Result<GamePlayer, PackageError> {
    let modules = sources(scripts)?;
    let ids: Vec<_> = plugins
        .shipped
        .iter()
        .filter(|p| p.kind == ModuleKind::Native)
        .collect();
    if modules.is_empty() && ids.is_empty() {
        return Ok(GamePlayer {
            binary: stock.find(program)?,
            index: CodeIndex::default(),
        });
    }
    let (binary, descriptions) = match native {
        NativeCode::Linked(descriptions) => (stock.find(program)?, descriptions.clone()),
        NativeCode::Build(build) => {
            let mut crates = Vec::new();
            for (path, source) in &modules {
                crates.push(module_crate(root, path, source)?);
            }
            for plugin in &ids {
                crates.push(native_crate(
                    &plugin.plugin.dir,
                    plugin.id().as_str(),
                    true,
                )?);
            }
            let binary = build_player(root, &crates, build, program)?;
            let descriptions = describe(&binary)?;
            (binary, descriptions)
        }
    };
    let mut index = CodeIndex {
        plugins: ids.iter().map(|p| p.id().to_string()).collect(),
        ..CodeIndex::default()
    };
    for (path, source) in modules {
        let description = descriptions.get(&path).ok_or_else(|| {
            PackageError::Code(format!(
                "{path}: the player doesn't link this native module"
            ))
        })?;
        let fingerprint = native_fingerprint(description.as_bytes(), Some(&source))
            .map_err(|e| PackageError::Code(format!("{path}: {e}")))?;
        index.native.insert(path, fingerprint);
    }
    Ok(GamePlayer { binary, index })
}

/// Each native module's manifest path and source folder, checked for hidden state as every load
/// in the editor is.
fn sources(scripts: Option<&ScriptsConfig>) -> Result<BTreeMap<String, PathBuf>, PackageError> {
    let mut out = BTreeMap::new();
    let Some(config) = scripts else {
        return Ok(out);
    };
    for module in config
        .modules
        .iter()
        .filter(|m| m.kind == ScriptKind::Native)
    {
        let path = module_name(module, &config.root);
        let source = module.source.clone().ok_or_else(|| {
            PackageError::Code(format!(
                "native module {path} has no `source` in concordia.toml: packaging links it into \
                 the player, so it needs the module's crate"
            ))
        })?;
        concordia_script_native::check_module_source(&source)
            .map_err(|e| PackageError::Code(format!("{path}: {e}")))?;
        out.insert(path, source);
    }
    Ok(out)
}

/// The crate holding the module `source` names: that folder, or the nearest one above it inside
/// the project (`source` may be the crate's `src`).
fn module_crate(root: &Path, path: &str, source: &Path) -> Result<NativeCrate, PackageError> {
    let dir = source
        .ancestors()
        .take_while(|d| d.starts_with(root))
        .find(|d| d.join("Cargo.toml").is_file())
        .ok_or_else(|| {
            PackageError::Code(format!(
                "native module {path}: no Cargo.toml in {} or above it",
                source.display()
            ))
        })?;
    native_crate(dir, path, false)
}

fn native_crate(dir: &Path, key: &str, plugin: bool) -> Result<NativeCrate, PackageError> {
    let package = concordia_evolve::package_name(&dir.join("Cargo.toml"))
        .map_err(|e| PackageError::Code(format!("{key}: {e}")))?;
    Ok(NativeCrate {
        package,
        dir: std::path::absolute(dir).map_err(|e| io(dir, e))?,
        key: key.to_owned(),
        plugin,
    })
}

/// Writes the generated crate, builds it and returns its binary, with its notices beside it.
fn build_player(
    root: &Path,
    crates: &[NativeCrate],
    build: &PlayerBuild,
    program: Program,
) -> Result<PathBuf, PackageError> {
    let engine = engine_dir(build)?;
    let dir = absolute(&root.join(CRATE_DIR).join(program.short()))?;
    let manifest = generated_manifest(&engine, crates, program, build.dev)?;
    write_if_changed(&dir.join("Cargo.toml"), &manifest)?;
    write_if_changed(&dir.join("src/main.rs"), &generated_main(crates, program))?;
    lock_as_engine(&engine, &dir)?;
    toolchain_as_engine(&engine, &dir)?;
    let target = match &build.target_dir {
        Some(dir) => absolute(dir)?,
        None => absolute(&root.join(TARGET_DIR).join(program.short()))?,
    };
    let mut command = Command::new(cargo_program());
    command
        .arg("build")
        .arg("--manifest-path")
        .arg(dir.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target);
    if build.release {
        command.arg("--release");
    }
    // In the engine's folder, so its toolchain and cargo settings apply.
    run_cargo(command.current_dir(&engine))?;
    let profile = if build.release { "release" } else { "debug" };
    let binary =
        target
            .join(profile)
            .join(format!("{}{}", program.bin(), std::env::consts::EXE_SUFFIX));
    let notices = generate_notices(&dir.join("Cargo.toml"), PLAYER_PACKAGE)?;
    write_player_notices(&binary, &notices)?;
    Ok(binary)
}

fn run_cargo(command: &mut Command) -> Result<(), PackageError> {
    let cannot = |e: std::io::Error| {
        PackageError::Code(format!(
            "this game has native modules, so packaging it needs Rust's cargo: {e}"
        ))
    };
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(cannot)?;
    let said = child.stderr.take().map(error_tail).unwrap_or_default();
    match child.wait().map_err(cannot)?.success() {
        true => Ok(()),
        false => Err(PackageError::Code(format!(
            "building the game's player failed:\n{said}"
        ))),
    }
}

/// The descriptions of the modules `player` links, by manifest path.
fn describe(player: &Path) -> Result<BTreeMap<String, String>, PackageError> {
    let out = Command::new(player)
        .arg(DESCRIBE_FLAG)
        .output()
        .map_err(|e| io(player, e))?;
    if !out.status.success() {
        return Err(PackageError::Code(format!(
            "the game's player can't describe its modules: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    serde_json::from_slice(&out.stdout)
        .map_err(|e| PackageError::Code(format!("the player's module descriptions: {e}")))
}

/// The engine checkout to build the player from.
fn engine_dir(build: &PlayerBuild) -> Result<PathBuf, PackageError> {
    engine_checkout(build.engine.as_deref())
}

/// The engine checkout: `given`, else `$CONCORDIA_ENGINE_SRC`, else the one this packager was
/// built from.
pub fn engine_checkout(given: Option<&Path>) -> Result<PathBuf, PackageError> {
    let dir = given
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os(ENGINE_ENV).map(PathBuf::from))
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    match dir.join("crates/concordia-player/Cargo.toml").is_file() {
        true => dir.canonicalize().map_err(|e| io(&dir, e)),
        false => Err(PackageError::Code(format!(
            "{} is not a Concordia source checkout; a game with native modules builds its player \
             from one: set {ENGINE_ENV}",
            dir.display()
        ))),
    }
}

/// The generated `Cargo.toml`: its own workspace, with the engine's profiles.
fn generated_manifest(
    engine: &Path,
    crates: &[NativeCrate],
    program: Program,
    dev: bool,
) -> Result<String, PackageError> {
    use toml::{Table, Value};
    let text = |s: &str| Value::String(s.to_owned());
    let path = |p: &Path| Value::String(p.to_string_lossy().into_owned());
    let mut player = Table::from_iter([(
        "path".to_owned(),
        path(&engine.join("crates").join(program.bin())),
    )]);
    if dev {
        player.insert("features".into(), Value::Array(vec![text("dev")]));
    }
    let mut dependencies = Table::from_iter([(program.bin().to_owned(), Value::Table(player))]);
    for (i, native) in crates.iter().enumerate() {
        let entry = Table::from_iter([
            ("package".to_owned(), text(&native.package)),
            ("path".to_owned(), path(&native.dir)),
        ]);
        dependencies.insert(crate_alias(i), Value::Table(entry));
    }
    let mut manifest = Table::from_iter([
        (
            "package".to_owned(),
            Value::Table(Table::from_iter([
                ("name".to_owned(), text(PLAYER_PACKAGE)),
                ("version".to_owned(), text("0.0.0")),
                ("edition".to_owned(), text("2024")),
                ("publish".to_owned(), Value::Boolean(false)),
            ])),
        ),
        (
            "bin".to_owned(),
            Value::Array(vec![Value::Table(Table::from_iter([
                ("name".to_owned(), text(program.bin())),
                ("path".to_owned(), text("src/main.rs")),
            ]))]),
        ),
        ("dependencies".to_owned(), Value::Table(dependencies)),
        ("workspace".to_owned(), Value::Table(Table::new())),
    ]);
    let file = engine.join("Cargo.toml");
    let workspace = std::fs::read_to_string(&file).map_err(|e| io(&file, e))?;
    let workspace: Table = toml::from_str(&workspace).map_err(|e| io(&file, e))?;
    if let Some(profiles) = workspace.get("profile") {
        manifest.insert("profile".into(), profiles.clone());
    }
    let body = toml::to_string(&manifest).map_err(|e| io(&file, e))?;
    Ok(format!(
        "# Generated by Concordia's packager; changes are lost.\n{body}"
    ))
}

/// The generated `main.rs`: `program` with every crate's module or plugin linked.
fn generated_main(crates: &[NativeCrate], program: Program) -> String {
    let links: String = crates
        .iter()
        .enumerate()
        .map(|(i, native)| {
            let (alias, key) = (crate_alias(i), &native.key);
            match native.plugin {
                true => format!("        .plugin({key:?}, {alias}::plugin)\n"),
                false => format!("        .module::<{alias}::ConcordiaModule>({key:?})\n"),
            }
        })
        .collect();
    let (short, lib) = (program.short(), program.bin().replace('-', "_"));
    format!(
        "//! Generated by Concordia's packager: the {short} with this game's native code linked in.\n\n\
         fn main() -> std::process::ExitCode {{\n    let code = {lib}::GameCode::new()\n\
         {links}        ;\n    {lib}::run(code)\n}}\n"
    )
}

/// The name the generated crate gives the `i`th native crate.
fn crate_alias(i: usize) -> String {
    format!("game_code_{i}")
}

/// Starts the generated crate's `Cargo.lock` from the engine's, so the player links the versions
/// the engine was tested with; again whenever the engine's changes.
fn lock_as_engine(engine: &Path, dir: &Path) -> Result<(), PackageError> {
    let source = engine.join("Cargo.lock");
    let lock = std::fs::read_to_string(&source).map_err(|e| io(&source, e))?;
    if write_if_changed(&dir.join("engine.lock"), &lock)? || !dir.join("Cargo.lock").is_file() {
        write_if_changed(&dir.join("Cargo.lock"), &lock)?;
    }
    Ok(())
}

/// Gives the generated crate the engine's toolchain file, so its notices describe the toolchain
/// that builds it.
fn toolchain_as_engine(engine: &Path, dir: &Path) -> Result<(), PackageError> {
    let source = engine.join(TOOLCHAIN_FILE);
    if !source.is_file() {
        return Ok(());
    }
    let text = std::fs::read_to_string(&source).map_err(|e| io(&source, e))?;
    write_if_changed(&dir.join(TOOLCHAIN_FILE), &text).map(|_| ())
}

/// Writes `text` to `path` unless it holds it already (a rewrite would rebuild); whether it did.
fn write_if_changed(path: &Path, text: &str) -> Result<bool, PackageError> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io(parent, e))?;
    }
    std::fs::write(path, text).map_err(|e| io(path, e))?;
    Ok(true)
}

fn absolute(path: &Path) -> Result<PathBuf, PackageError> {
    std::path::absolute(path).map_err(|e| io(path, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_generated_crate_links_each_module_and_plugin() {
        let native = |package: &str, key: &str, plugin| NativeCrate {
            package: package.into(),
            dir: PathBuf::from("/game").join(package),
            key: key.into(),
            plugin,
        };
        let crates = [
            native("fog", "build/fog", false),
            native("hello", "acme.hello", true),
        ];
        let main = generated_main(&crates, Program::Player);
        assert!(main.contains(".module::<game_code_0::ConcordiaModule>(\"build/fog\")"));
        assert!(main.contains(".plugin(\"acme.hello\", game_code_1::plugin)"));
        let engine = engine_dir(&PlayerBuild::default()).unwrap();
        let manifest: toml::Table =
            toml::from_str(&generated_manifest(&engine, &crates, Program::Player, true).unwrap())
                .unwrap();
        let dependencies = &manifest["dependencies"];
        assert_eq!(dependencies["game_code_0"]["package"].as_str(), Some("fog"));
        assert_eq!(
            dependencies["concordia-player"]["features"][0].as_str(),
            Some("dev")
        );
        assert!(manifest.contains_key("workspace") && manifest.contains_key("profile"));
        let server = generated_main(&crates, Program::Server);
        assert!(server.contains("concordia_server::run(code)"), "{server}");
        assert!(!server.contains("concordia_player"), "{server}");
    }
}
