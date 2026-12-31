//! Packaging a project (M19 19.9): the one path behind `concordia package`, `package.build` and
//! the editor's Export. It finds the player, bundles the game for this machine's platform and
//! writes a [`PackageReport`] beside the bundle, whether or not the build succeeded.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_assets::AssetDb;
use concordia_runtime::{PackageSection, Project};
use concordia_shaders::ShaderCompiler;

use crate::bundle::PackageOptions;
use crate::error::PackageError;
use crate::native::{NativeCode, PlayerBuild};
use crate::pack::check_name;
use crate::package::Layout;
use crate::package::PlayerInfo;
use crate::program::Program;
use crate::report::PackageReport;
use crate::ship::{Bundle, BundleOptions, bundle_project};
use crate::stock::StockPlayer;

/// The output folder when none is given, in the project.
pub const DEFAULT_OUT: &str = "dist";
/// The version of a game whose `[package]` gives none.
const DEFAULT_VERSION: &str = "0.1.0";

/// Opens the project's asset database with its importers.
pub type AssetOpener = Arc<dyn Fn() -> Result<AssetDb, String> + Send + Sync>;

/// What to build.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PackageRequest {
    /// The folder the bundle, its archive and the report go in.
    pub out: PathBuf,
    /// The game's version (`None`: `[package] version`, else `0.1.0`).
    pub version: Option<String>,
    /// Serve the Engine API on localhost (ADR-0400 D8). The version gains `+dev`, so its archive
    /// never takes a release's name.
    pub dev: bool,
    /// The dedicated server instead of the game (Linux; M22 22.4b).
    pub server: bool,
    /// Write the pack as a folder, for debugging.
    pub loose: bool,
    /// The caller's own warnings, for the report.
    pub warnings: Vec<String>,
}

/// Packages one project.
#[derive(Clone)]
pub struct Packager {
    root: PathBuf,
    assets: AssetOpener,
    player: Option<PathBuf>,
    native: NativeCode,
    compiler: Option<Arc<dyn ShaderCompiler>>,
}

impl std::fmt::Debug for Packager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Packager")
            .field("root", &self.root)
            .field("player", &self.player)
            .field("native", &self.native)
            .finish_non_exhaustive()
    }
}

impl Packager {
    /// Packages the project at `root`, whose assets `assets` opens.
    pub fn new(root: impl Into<PathBuf>, assets: AssetOpener) -> Self {
        Self {
            root: root.into(),
            assets,
            player: None,
            native: NativeCode::default(),
            compiler: None,
        }
    }

    /// Ships this stock player instead of the installed one; it must still be this engine's, and
    /// a dev player exactly for dev builds.
    #[must_use]
    pub fn with_player(mut self, player: impl Into<PathBuf>) -> Self {
        self.player = Some(player.into());
        self
    }

    /// Takes the game's native code from `native`; each request decides whether it is a dev build.
    #[must_use]
    pub fn with_native(mut self, native: NativeCode) -> Self {
        self.native = native;
        self
    }

    /// Compiles shaders with `compiler`.
    #[must_use]
    pub fn with_compiler(mut self, compiler: Arc<dyn ShaderCompiler>) -> Self {
        self.compiler = Some(compiler);
        self
    }

    /// Builds what `request` asks for and writes the report. A failed build is a report with its
    /// `error`; `Err` means the project or the report's folder can't be used at all. Takes
    /// minutes: call it off the engine thread.
    pub fn build(&self, request: &PackageRequest) -> Result<PackageReport, PackageError> {
        let project = Project::load(&self.root).map_err(|e| PackageError::Cook(e.to_string()))?;
        let section = project.manifest.package.clone().unwrap_or_default();
        let mut report = PackageReport {
            game: project.manifest.project.name.clone(),
            version: version(request, &section),
            dev: request.dev,
            server: request.server,
            warnings: request.warnings.clone(),
            ..PackageReport::default()
        };
        let made = self
            .bundle(request, &section, &report.version)
            .and_then(|bundle| report.succeed(&bundle, &request.out).map(|()| bundle));
        match made {
            Ok(bundle) => report
                .warnings
                .extend(debug_player(&bundle.packaged.player)),
            Err(e) => report.fail(&e),
        }
        report.write(&request.out)?;
        Ok(report)
    }

    fn bundle(
        &self,
        request: &PackageRequest,
        section: &PackageSection,
        version: &str,
    ) -> Result<Bundle, PackageError> {
        if request.server && request.dev {
            return Err(PackageError::Bundle(
                "a server has no Engine API, so there is no dev build of one".into(),
            ));
        }
        let program = match request.server {
            true => Program::Server,
            false => Program::Player,
        };
        let options = BundleOptions {
            package: PackageOptions {
                program,
                player: StockPlayer::Checked {
                    path: self.player.clone(),
                    dev: request.dev,
                },
                native: self.native_for(request.dev),
                backend: None,
                version: version.to_owned(),
                layout: match request.loose {
                    true => Layout::Loose,
                    false => Layout::Packed,
                },
                compiler: self.compiler.clone(),
            },
            icon: self.icon(section)?,
            identifier: section.identifier.clone(),
        };
        let mut db = (self.assets)().map_err(PackageError::Cook)?;
        bundle_project(&self.root, &mut db, &request.out, &options)
    }

    fn native_for(&self, dev: bool) -> NativeCode {
        match &self.native {
            NativeCode::Build(build) => NativeCode::Build(PlayerBuild {
                dev,
                ..build.clone()
            }),
            linked @ NativeCode::Linked(_) => linked.clone(),
        }
    }

    /// `[package] icon`, which must be a file in the project.
    fn icon(&self, section: &PackageSection) -> Result<Option<PathBuf>, PackageError> {
        let Some(icon) = &section.icon else {
            return Ok(None);
        };
        check_name(icon).map_err(|_| {
            PackageError::Bundle(format!(
                "[package] icon {icon:?} must be a project-relative path, without .."
            ))
        })?;
        Ok(Some(self.root.join(icon)))
    }
}

/// The version a build carries.
fn version(request: &PackageRequest, section: &PackageSection) -> String {
    let given = request.version.as_deref().or(section.version.as_deref());
    let version = given.unwrap_or(DEFAULT_VERSION);
    match (request.dev, version.contains('+')) {
        (false, _) => version.to_owned(),
        (true, false) => format!("{version}+dev"),
        (true, true) => format!("{version}.dev"),
    }
}

/// A warning when `player` is an unoptimized build.
fn debug_player(player: &Path) -> Option<String> {
    let info = PlayerInfo::of(player).ok()?;
    (!info.optimized).then(|| {
        format!(
            "{} is a debug build: the game runs slowly and is larger than a release one",
            player.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dev_version_never_names_a_release() {
        let section = PackageSection {
            version: Some("1.2.0".into()),
            ..PackageSection::default()
        };
        let mut request = PackageRequest::default();
        assert_eq!(version(&request, &PackageSection::default()), "0.1.0");
        assert_eq!(version(&request, &section), "1.2.0");
        request.dev = true;
        assert_eq!(version(&request, &section), "1.2.0+dev");
        request.version = Some("2.0.0+b7".into());
        assert_eq!(version(&request, &section), "2.0.0+b7.dev");
    }

    /// A build that can't start still leaves a report saying why.
    #[test]
    fn a_failed_build_writes_its_report() {
        let dir = tempfile::tempdir().unwrap();
        let toml = "[project]\nname = \"g\"\n[package]\nicon = \"../secret.png\"\n";
        std::fs::write(dir.path().join("concordia.toml"), toml).unwrap();
        let packager = Packager::new(dir.path(), Arc::new(|| Err("no assets".into())));
        let request = PackageRequest {
            out: dir.path().join(DEFAULT_OUT),
            ..PackageRequest::default()
        };
        let report = packager.build(&request).unwrap();
        assert!(!report.ok && report.bundle.is_none());
        assert!(report.error.as_deref().unwrap().contains("[package] icon"));
        assert_eq!(PackageReport::read(&request.out).unwrap(), Some(report));
    }
}
