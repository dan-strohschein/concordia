//! What the player opens: the game's package (`package.ron` and its packs) from its install
//! folder, with `[saves]` in the platform's per-user folder (`location = "user"`), the engine's
//! state, the log and the package's project files beside them, and the window the saved
//! settings ask for. Assets and shaders come only from the pack: nothing imports or compiles.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_api::EngineConfig;
use concordia_assets::{AssetsModule, PackSource};
use concordia_evolve::{NativeHost, PluginId};
use concordia_net_engine::NetRole;
use concordia_package::{
    NO_BACKEND, PackSet, PackageManifest, PackedCode, open_package, unpack_files,
};
#[cfg(feature = "window")]
use concordia_platform::WindowDesc;
use concordia_runtime::{
    AppError, BackendChoice, PlayError, Playback, ProjectTools, ProjectWith, RENDERS, SaveLocation,
    SavesSection,
};
use concordia_save::{Os, PlatformEnv, SaveStore, UserFolder};
use concordia_script_protocol::save::UserSettings;
#[cfg(feature = "window")]
use concordia_script_protocol::save::WindowMode;
use concordia_script_wasm::WasmPluginHost;
use concordia_scripting::ScriptsModule;
#[cfg(feature = "window")]
use concordia_shaders::{PrecompiledCompiler, ShaderCompiler, ShaderStore};

use crate::{GameCode, PlayerError};

/// The log file, relative to the per-user folder.
pub const LOG_FILE: &str = "logs/player.log";

/// The certificate a dedicated server writes in its data folder, and its players ship or are given.
pub const SERVER_CERT: &str = "server.cert.der";

/// The engine's own state (scene journals, native module copies), relative to the per-user
/// folder.
pub const STATE_DIR: &str = "engine";

/// The package's project files (scenes, templates, game code) as the engine reads them,
/// relative to the per-user folder; generated shader sources and other derived data the engine
/// writes go in its `.concordia` folder.
pub const GAME_DIR: &str = "game";

/// A game's opened package: its `package.ron`, its packs, and the asset source over them.
pub struct Package {
    /// `package.ron`.
    pub manifest: PackageManifest,
    /// The packs, base first.
    pub packs: Arc<PackSet>,
    /// The assets, read from the packs only.
    pub assets: Arc<PackSource>,
    /// The game's precompiled WASM, and which native code its player must link.
    pub code: PackedCode,
}

impl std::fmt::Debug for Package {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Package")
            .field("manifest", &self.manifest)
            .field("assets", &self.assets)
            .finish_non_exhaustive()
    }
}

impl Package {
    /// Opens the package in `dir` (its `package.ron` and packs).
    pub fn open(dir: &Path) -> Result<Self, PlayerError> {
        let (manifest, packs) = open_package(dir)?;
        let code = PackedCode::read(&packs)?;
        let packs = Arc::new(packs);
        let assets = Arc::new(PackSource::open(Box::new(Arc::clone(&packs)))?);
        Ok(Self {
            manifest,
            packs,
            assets,
            code,
        })
    }

    /// The game's `concordia.toml`, as the cook stripped it.
    pub fn project_manifest(&self) -> Result<String, PlayerError> {
        let bytes = self.assets.file("concordia.toml")?;
        String::from_utf8(bytes).map_err(|_| {
            PlayerError::Package(concordia_package::PackageError::Manifest(
                "the packed concordia.toml is not UTF-8".into(),
            ))
        })
    }
}

/// What the player adds to the play-time modules: the package, and the native code linked into
/// this binary. Assets load only from its packs, shaders and WASM only from its precompiled
/// modules (a missing one is an error naming it).
#[derive(Debug, Clone, Default)]
pub struct PlayerTools {
    package: Option<Arc<Package>>,
    code: GameCode,
}

impl PlayerTools {
    /// Tools reading `package` and running `code`.
    pub fn new(package: Arc<Package>, code: GameCode) -> Self {
        Self {
            package: Some(package),
            code,
        }
    }

    /// The package, when there is one.
    pub fn package(&self) -> Option<&Arc<Package>> {
        self.package.as_ref()
    }
}

impl ProjectTools for PlayerTools {
    fn extend_assets(
        &self,
        _: &ProjectWith<Self>,
        assets: AssetsModule,
    ) -> Result<AssetsModule, AppError> {
        Ok(match &self.package {
            Some(p) => assets.with_pack(Arc::clone(&p.assets)),
            None => assets,
        })
    }

    fn extend_scripts(&self, scripts: ScriptsModule) -> Result<ScriptsModule, AppError> {
        Ok(match &self.package {
            Some(p) => scripts.with_packaged(self.code.scripts(&p.code)),
            None => scripts,
        })
    }

    fn extend_wasm_plugins(&self, wasm: WasmPluginHost) -> Result<WasmPluginHost, AppError> {
        Ok(match &self.package {
            Some(p) => wasm.with_packaged(p.code.plugins.clone()),
            None => wasm,
        })
    }

    fn link_plugins(&self, mut native: NativeHost) -> Result<NativeHost, AppError> {
        let Some(package) = &self.package else {
            return Ok(native);
        };
        for (id, make) in self.code.plugins(&package.code.index) {
            let id = PluginId::new(id).map_err(|e| AppError::Manifest {
                path: concordia_package::CODE_INDEX.into(),
                message: e.to_string(),
            })?;
            native = native.link(id, make());
        }
        Ok(native)
    }

    #[cfg(feature = "window")]
    fn shader_compiler(&self, project: &ProjectWith<Self>) -> Option<Arc<dyn ShaderCompiler>> {
        let package = self.package.as_ref()?;
        let roots = concordia_runtime::shader_roots(&project.root.join(".concordia/ddc"))
            .inspect_err(
                |e| tracing::error!(target: "concordia::player", error = %e, "no shader roots"),
            )
            .ok()?;
        let store: Arc<dyn ShaderStore> = package.packs.clone();
        Some(Arc::new(PrecompiledCompiler::new(
            roots,
            store,
            package.manifest.engine_version.clone(),
        )))
    }
}

/// A project as the player plays it.
pub type PlayerProject = ProjectWith<PlayerTools>;

/// A game ready to play: its project, per-user folder and saved settings.
#[derive(Debug, Clone)]
pub struct Launch {
    /// The project: its files unpacked in the per-user folder, its `[saves]` and engine state
    /// there too, its assets and shaders from the package.
    pub project: PlayerProject,
    /// The game's per-user folder.
    pub user: UserFolder,
    /// The player's saved settings (defaults when there are none).
    pub settings: UserSettings,
}

impl Launch {
    /// Opens the game installed at `install` (the folder holding `package.ron`), with its
    /// per-user folder resolved from `env`, for a game without native code.
    pub fn prepare(install: &Path, env: &PlatformEnv) -> Result<Self, PlayerError> {
        Self::prepare_with(install, env, GameCode::new())
    }

    /// As [`Launch::prepare`], with the game's native `code`; an error when the game needs code
    /// that isn't in it.
    pub fn prepare_with(
        install: &Path,
        env: &PlatformEnv,
        code: GameCode,
    ) -> Result<Self, PlayerError> {
        Self::prepare_as(install, code, env.os, |project, saves| {
            project.user_folder_in(saves, env)
        })
    }

    /// As [`Launch::prepare_with`], keeping everything the game writes in `folder` (a server's
    /// own, not a player's).
    pub fn prepare_in(
        install: &Path,
        folder: UserFolder,
        code: GameCode,
    ) -> Result<Self, PlayerError> {
        let os = PlatformEnv::current().os;
        Self::prepare_as(install, code, os, |_, _| Ok(folder))
    }

    fn prepare_as(
        install: &Path,
        code: GameCode,
        os: Os,
        folder: impl FnOnce(&PlayerProject, &SavesSection) -> Result<UserFolder, AppError>,
    ) -> Result<Self, PlayerError> {
        let package = Arc::new(Package::open(install)?);
        code.check(&package.code.index)?;
        let mut project = PlayerProject::from_manifest_text(install, &package.project_manifest()?)?
            .with_tools(PlayerTools::new(Arc::clone(&package), code));
        // Every game has a player with settings, so `[saves]` is on even where the project left it
        // out: its module is what applies the saved settings.
        let saves = SavesSection {
            location: SaveLocation::User,
            ..project.manifest.saves.take().unwrap_or_default()
        };
        let user = folder(&project, &saves)?;
        project.manifest.saves = Some(saves);
        if RENDERS && let Some(render) = &mut project.manifest.render {
            render.backend = backend_of(&package.manifest)?;
        }
        project.root = user.root().join(GAME_DIR);
        unpack_files(&package.packs, &project.root)?;
        let project = project
            .with_user_folder(user.clone())
            .with_state_dir(user.root().join(STATE_DIR));
        let settings = settings_for(&SaveStore::new(user.clone()), os)?;
        Ok(Self {
            project,
            user,
            settings,
        })
    }

    /// The engine's settings, with audio as `playback` wants (a window plays on the device).
    pub fn engine_config(&self, playback: Playback) -> Result<EngineConfig, PlayerError> {
        Ok(self.project.engine_config_for(playback)?)
    }

    /// The window: the manifest's, as the saved settings change it.
    #[cfg(feature = "window")]
    pub fn window(&self) -> WindowDesc {
        window_for(&self.project.manifest.window, &self.settings)
    }

    /// Makes the game join the server at `address` when it starts to play, trusting only the
    /// certificate in the file `cert` (none: the one `[net] pin_file` names).
    pub fn join(&mut self, address: &str, cert: Option<&Path>) -> Result<(), PlayerError> {
        let net = self.project.manifest.net.as_mut();
        let net = net.ok_or_else(|| refused("this game has no [net] section"))?;
        net.role = NetRole::Client;
        address.clone_into(&mut net.connect);
        if let Some(cert) = cert {
            net.pin_file = std::path::absolute(cert)
                .map_err(|e| refused(format!("{}: {e}", cert.display())))?
                .to_string_lossy()
                .into_owned();
        }
        net.check().map_err(refused)
    }

    /// The log file in the per-user folder.
    pub fn log_file(&self) -> PathBuf {
        self.user.root().join(LOG_FILE)
    }

    /// The scene the game opens with (the package's entry scene).
    pub fn scene(&self) -> Option<String> {
        self.project
            .tools()
            .package()
            .map(|p| p.manifest.entry_scene.clone())
    }
}

/// The backend the package's shaders are for.
fn backend_of(manifest: &PackageManifest) -> Result<BackendChoice, PlayerError> {
    let bad = |why| PlayerError::Package(concordia_package::PackageError::Manifest(why));
    if manifest.backend == NO_BACKEND {
        return Err(bad(
            "this is a dedicated server's package, which has no shaders; play the game's own"
                .into(),
        ));
    }
    let backend = manifest.backend.parse();
    backend.map_err(|e| bad(format!("backend: {e}")))
}

fn refused(why: impl std::fmt::Display) -> PlayerError {
    PlayerError::Play(PlayError::Failed(format!("cannot join a server: {why}")))
}

/// Where a packaged player finds its package: beside the binary, or in a macOS bundle's
/// `Contents/Resources` when the binary is in `Contents/MacOS`.
pub fn install_dir(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    let resources = dir.parent().map(|contents| contents.join("Resources"));
    match resources {
        Some(r) if dir.ends_with("Contents/MacOS") => Some(r),
        _ => Some(dir.to_path_buf()),
    }
}

/// The saved settings; on the first launch, the platform's starting ones, saved so the player can
/// change them. A Mac starts at low quality: its GPU traces rays in hardware but not fast enough
/// for the high GI tier at a Retina display's full size.
fn settings_for(store: &SaveStore, os: Os) -> Result<UserSettings, PlayerError> {
    if let Some(saved) = store.saved_settings()? {
        return Ok(saved);
    }
    let mut settings = UserSettings::default();
    if os == Os::MacOs {
        settings.quality = 0;
        store.write_settings(&settings)?;
    }
    Ok(settings)
}

/// `window` with the saved window mode and resolution applied: either fullscreen mode opens
/// borderless fullscreen (exclusive fullscreen isn't built), and a resolution of `[0, 0]` keeps
/// the manifest's size.
#[cfg(feature = "window")]
pub fn window_for(window: &WindowDesc, settings: &UserSettings) -> WindowDesc {
    let mut window = window.clone();
    window.fullscreen |= settings.window_mode != WindowMode::Windowed;
    if let [Some(width), Some(height)] = settings.resolution.map(std::num::NonZeroU32::new) {
        (window.width, window.height) = (width, height);
    }
    window
}

#[cfg(all(test, feature = "window"))]
mod tests {
    use super::*;

    /// Saved settings change the manifest's window: fullscreen modes, and a non-zero resolution.
    #[test]
    fn saved_settings_shape_the_window() {
        let base = WindowDesc::default();
        let same = window_for(&base, &UserSettings::default());
        assert_eq!(same, base);
        let settings = UserSettings {
            window_mode: WindowMode::WindowedFullscreen,
            resolution: [1920, 1080],
            ..UserSettings::default()
        };
        let changed = window_for(&base, &settings);
        assert!(changed.fullscreen);
        assert_eq!((changed.width.get(), changed.height.get()), (1920, 1080));
        let half = UserSettings {
            resolution: [1920, 0],
            ..UserSettings::default()
        };
        assert_eq!(window_for(&base, &half).width, base.width);
    }

    /// A Mac's first launch saves low quality; later launches, and other platforms, keep what the
    /// player has.
    #[test]
    fn a_macs_first_launch_starts_at_low_quality() {
        let dir = tempfile::tempdir().unwrap();
        let env = |os| PlatformEnv {
            os,
            home: Some(dir.path().to_owned()),
            xdg_data_home: Some(dir.path().to_owned()),
            appdata: None,
        };
        let store = |os| SaveStore::new(UserFolder::for_game("lamp", &env(os)).unwrap());
        let mac = store(Os::MacOs);
        assert_eq!(settings_for(&mac, Os::MacOs).unwrap().quality, 0);
        assert_eq!(mac.read_settings().unwrap().quality, 0, "saved");
        let raised = UserSettings {
            quality: 2,
            ..UserSettings::default()
        };
        mac.write_settings(&raised).unwrap();
        assert_eq!(settings_for(&mac, Os::MacOs).unwrap(), raised);
        let linux = store(Os::Linux);
        let default = settings_for(&linux, Os::Linux).unwrap();
        assert_eq!(default, UserSettings::default());
        assert!(linux.saved_settings().unwrap().is_none(), "nothing written");
    }

    /// The package sits beside the binary, or in a macOS bundle's `Resources`.
    #[test]
    fn the_install_folder_is_beside_the_binary() {
        let flat = install_dir(Path::new("/games/lamp/concordia-player")).unwrap();
        assert_eq!(flat, Path::new("/games/lamp"));
        let app = install_dir(Path::new("/A/Lamp.app/Contents/MacOS/concordia-player")).unwrap();
        assert_eq!(app, Path::new("/A/Lamp.app/Contents/Resources"));
    }
}
