//! One package folder (M19 integration): cook a project for the host, compile its shaders, write `package.ron` and the pack, and copy
//! the player binary beside them. Platform wrappers (`.app`, tarball, zip) are 19.8's.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_assets::AssetDb;
use concordia_rhi::Backend;
use concordia_shaders::{ShaderCompiler, Target};

use crate::cook::{CodeContributor, CookContributor, Reach, cook};
use crate::error::{PackageError, io};
use crate::native::{NativeCode, game_player};
use crate::package::{
    ENGINE_VERSION, Layout, NO_BACKEND, PACKAGE_FORMAT, PackageManifest, write_package,
};
use crate::plugins::Plugins;
use crate::program::Program;
use crate::shaders::{SHADER_PREFIX, ShaderContributor};
use crate::stock::StockPlayer;

/// How to package a project.
#[derive(Clone)]
pub struct PackageOptions {
    /// What the package is for.
    pub program: Program,
    /// The stock player, copied into the bundle of a game without native code.
    pub player: StockPlayer,
    /// Where the player for a game with native modules or plugins comes from.
    pub native: NativeCode,
    /// The GPU backend to cook shaders for (`None`: the project's on this host).
    pub backend: Option<Backend>,
    /// The game's version (`package.ron`).
    pub version: String,
    /// A `.cpak` file or a loose folder.
    pub layout: Layout,
    /// The compiler the cook uses (`None`: the pinned `slangc` behind the project DDC).
    pub compiler: Option<Arc<dyn ShaderCompiler>>,
}

impl std::fmt::Debug for PackageOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackageOptions")
            .field("program", &self.program)
            .field("player", &self.player)
            .field("native", &self.native)
            .field("backend", &self.backend)
            .field("version", &self.version)
            .field("layout", &self.layout)
            .field(
                "compiler",
                &self.compiler.as_ref().map(|c| c.version().to_owned()),
            )
            .finish()
    }
}

/// What [`package_project`] wrote.
#[derive(Debug, Clone)]
pub struct Packaged {
    /// The bundle folder.
    pub dir: PathBuf,
    /// The player binary copied into it: the stock one, or the one built for this game.
    pub player: PathBuf,
    /// Its `package.ron`.
    pub manifest: PackageManifest,
    /// What the cook reached.
    pub reach: Reach,
    /// Precompiled shader modules in the pack.
    pub shaders: usize,
    /// Uncompressed bytes of every pack entry.
    pub raw_bytes: u64,
}

/// The lowercase name `package.ron` records for `backend`.
pub fn backend_name(backend: Backend) -> &'static str {
    match backend {
        Backend::Metal => "metal",
        Backend::Vulkan => "vulkan",
    }
}

/// Packages the project at `root` (its assets in `db`, opened with the project's importers) into
/// the bundle folder `out`: `package.ron`, the base pack (a player's with the game's shaders for the
/// host), and the program's binary.
pub fn package_project(
    root: &Path,
    db: &mut AssetDb,
    out: &Path,
    options: &PackageOptions,
) -> Result<Packaged, PackageError> {
    if options.version.trim().is_empty() {
        return Err(PackageError::Manifest("the game's version is empty".into()));
    }
    let project =
        concordia_runtime::Project::load(root).map_err(|e| PackageError::Cook(e.to_string()))?;
    let ddc = root.join(".concordia/ddc");
    let shaders = match options.program {
        Program::Player => Some(host_shaders(&project, options, &ddc)?),
        Program::Server => None,
    };
    let (player, code) = game_code(root, &project, options, &ddc)?;
    let backend = match &shaders {
        Some((backend, _)) => backend_name(*backend),
        None => NO_BACKEND,
    };
    let mut contributors: Vec<&dyn CookContributor> = vec![&code];
    if let Some((_, shaders)) = &shaders {
        contributors.insert(0, shaders);
    }
    let cooked = cook(root, db, &contributors)?;
    let manifest = PackageManifest {
        format: PACKAGE_FORMAT,
        game: cooked.game.clone(),
        version: options.version.clone(),
        engine_version: ENGINE_VERSION.to_owned(),
        backend: backend.to_owned(),
        entry_scene: cooked.entry_scene.clone(),
        packs: Vec::new(),
    };
    let manifest = write_package(out, manifest, &cooked.entries, options.layout)?;
    copy_player(&player, &out.join(player.file_name().unwrap_or_default()))?;
    Ok(Packaged {
        dir: out.to_path_buf(),
        player,
        manifest,
        shaders: cooked
            .entries
            .keys()
            .filter(|n| n.starts_with(SHADER_PREFIX))
            .count(),
        raw_bytes: cooked.bytes(),
        reach: cooked.reach,
    })
}

/// The backend the package's shaders are for, and what cooks them.
fn host_shaders(
    project: &concordia_runtime::Project,
    options: &PackageOptions,
    ddc: &Path,
) -> Result<(Backend, ShaderContributor), PackageError> {
    let backend = match options.backend {
        Some(b) => b,
        None => project
            .render_backend()
            .map_err(|e| PackageError::Cook(e.to_string()))?,
    };
    let compiler = match &options.compiler {
        Some(c) => Arc::clone(c),
        None => concordia_shaders::dev_compiler(ddc)
            .map_err(|e| PackageError::Cook(format!("shaders: {e}")))?,
    };
    let shaders = ShaderContributor::new(
        Target::from(backend),
        ddc,
        concordia_runtime::effective_closure_budget(project.closure_budget()),
        compiler,
    );
    Ok((backend, shaders))
}

/// Puts the player binary at `to`: a hard link when the file system allows (the binary is only
/// read), else a copy.
fn copy_player(from: &Path, to: &Path) -> Result<(), PackageError> {
    if to.exists() {
        std::fs::remove_file(to).map_err(|e| io(to, e))?;
    }
    match std::fs::hard_link(from, to) {
        Ok(()) => Ok(()),
        Err(_) => std::fs::copy(from, to).map(|_| ()).map_err(|e| io(to, e)),
    }
}

/// The player binary `project` ships, and the cook's contributor for the rest of its code.
fn game_code(
    root: &Path,
    project: &concordia_runtime::Project,
    options: &PackageOptions,
    ddc: &Path,
) -> Result<(PathBuf, CodeContributor), PackageError> {
    let path = root.join("concordia.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| io(&path, e))?;
    let manifest = toml::from_str(&text).map_err(|e| io(&path, e))?;
    let plugins = Plugins::open(root, &manifest)?;
    let scripts = project.scripts();
    let player = game_player(
        root,
        scripts.as_ref(),
        &plugins,
        &options.player,
        &options.native,
        options.program,
    )?;
    let code = CodeContributor {
        scripts,
        plugins,
        index: player.index,
        ddc: ddc.to_path_buf(),
    };
    Ok((player.binary, code))
}
