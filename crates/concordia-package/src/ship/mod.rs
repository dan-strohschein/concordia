//! Platform bundles (M19 19.8): what a player double-clicks. [`bundle_project`] packages a
//! project for this machine's platform (D12), lays it out as the platform expects, adds the
//! third-party notices and the asset licence report, and archives it:
//!
//! - **macOS:** `<Game>.app`, ad-hoc signed, in a zip.
//! - **Linux:** a folder, in a `.tar.gz`.
//! - **Windows:** a folder whose `.exe` has the icon and opens no console, in a zip. Unsigned.
//!
//! A dedicated server (`Program::Server`) is a Linux folder with a `server.toml` to edit.
//!
//! Archives have fixed times, order, owners and modes, so two bundles of one project are
//! byte-identical.

mod archive;
mod icon;
mod licences;
mod pe;
mod plan;
mod plist;
mod sign;
mod zip;

use std::path::{Path, PathBuf};

use concordia_assets::AssetDb;
use concordia_save::{Os, PlatformEnv};

use crate::bundle::{PackageOptions, Packaged, package_project};
use crate::error::{PackageError, io};
use crate::notices::{NOTICES_FILE, player_notices};
use crate::package::PACKAGE_FILE;
use crate::program::Program;

pub use licences::{ASSET_LICENCES_FILE, AssetLicence, AssetLicences};

use icon::Icon;
use plan::Plan;

/// The settings file a server ships: every setting `concordia-server` reads, left as the game has it.
const SERVER_SETTINGS: &str = include_str!("server.toml");

/// How to bundle a project.
#[derive(Debug, Clone)]
pub struct BundleOptions {
    /// How to package it. The bundle holds its own copy of the player, named after the game.
    pub package: PackageOptions,
    /// A square PNG of at least 256 pixels (`None`: the engine's icon). Unused on Linux.
    pub icon: Option<PathBuf>,
    /// The macOS bundle identifier (`None`: `dev.concordia.<game>`).
    pub identifier: Option<String>,
}

/// What [`bundle_project`] wrote.
#[derive(Debug, Clone)]
pub struct Bundle {
    /// The bundle: a folder, or a macOS `.app`.
    pub root: PathBuf,
    /// The binary to run.
    pub executable: PathBuf,
    /// The archive to hand out.
    pub archive: PathBuf,
    /// What was packaged; its `dir` is the folder in the bundle that holds `package.ron`.
    pub packaged: Packaged,
    /// The licence of every asset and file that ships.
    pub licences: AssetLicences,
    /// Problems that didn't stop the bundle, the cook's included.
    pub warnings: Vec<String>,
}

/// Packages the project at `root` (its assets in `db`, opened with the project's importers) for
/// this machine's platform, writing the bundle and its archive into the folder `out`. An earlier
/// bundle of the same game and version there is replaced.
pub fn bundle_project(
    root: &Path,
    db: &mut AssetDb,
    out: &Path,
    options: &BundleOptions,
) -> Result<Bundle, PackageError> {
    let os = PlatformEnv::current().os;
    let project =
        concordia_runtime::Project::load(root).map_err(|e| PackageError::Cook(e.to_string()))?;
    let game = &project.manifest.project.name;
    let version = &options.package.version;
    let program = options.package.program;
    if program == Program::Server && project.manifest.net.is_none() {
        return Err(PackageError::Bundle(
            "this project has no [net] section, so nobody could join its server".into(),
        ));
    }
    let plan = Plan::new(program, os, game, version, std::env::consts::ARCH)?;
    // Checked before the cook, which takes minutes.
    let icon = Icon::load(options.icon.as_deref())?;

    clear_old(&out.join(&plan.root), &plan)?;
    let data = out.join(&plan.data);
    let packaged = package_project(root, db, &data, &options.package)?;
    let notices = player_notices(&packaged.player, program)?;
    let licences = licences::report(root, &packaged.reach)?;
    write(&data.join(NOTICES_FILE), notices.as_bytes())?;
    write(
        &data.join(ASSET_LICENCES_FILE),
        licences.to_markdown(game).as_bytes(),
    )?;
    if program == Program::Server {
        write(&data.join("server.toml"), SERVER_SETTINGS.as_bytes())?;
    }
    let mut warnings = packaged.reach.warnings.clone();
    warnings.extend(licences.warning());

    let executable = out.join(&plan.executable);
    take_player(&packaged.player, &data, &executable)?;
    match os {
        Os::Linux => {}
        Os::Windows => warnings.extend(brand_exe(&executable, &icon)?),
        Os::MacOs => {
            let app = plist::AppInfo::new(&plan, game, version, options.identifier.as_deref())?;
            finish_app(out, &plan, &app, &icon)?;
            sign::sign(&out.join(&plan.root))?;
        }
    }
    let archive = out.join(&plan.archive);
    archive::write(os, out, &plan, &archive)?;
    Ok(Bundle {
        root: out.join(&plan.root),
        executable,
        archive,
        packaged,
        licences,
        warnings,
    })
}

/// Removes an earlier bundle at `root`. A folder there that isn't one is an error.
fn clear_old(root: &Path, plan: &Plan) -> Result<(), PackageError> {
    if !root.exists() {
        return Ok(());
    }
    let package = plan.within_root(&plan.data).join(PACKAGE_FILE);
    if !root.join(package).is_file() {
        return Err(PackageError::Bundle(format!(
            "{} exists and isn't a bundle; move it away or choose another folder",
            root.display()
        )));
    }
    std::fs::remove_dir_all(root).map_err(|e| io(root, e))
}

/// Puts a copy of the player `from` at `to` and removes the one `package_project` left in
/// `data`: that may be a hard link to the build's own binary, which must not be edited.
fn take_player(from: &Path, data: &Path, to: &Path) -> Result<(), PackageError> {
    let left = data.join(from.file_name().unwrap_or_default());
    std::fs::remove_file(&left).map_err(|e| io(&left, e))?;
    make_parent(to)?;
    std::fs::copy(from, to).map_err(|e| io(to, e))?;
    make_executable(to)
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), PackageError> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(|e| io(path, e))
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> Result<(), PackageError> {
    Ok(())
}

/// Gives a Windows player its icon and stops it opening a console. Returns a warning when the
/// player has resources of its own, which are kept.
fn brand_exe(path: &Path, icon: &Icon) -> Result<Option<String>, PackageError> {
    let bytes = std::fs::read(path).map_err(|e| io(path, e))?;
    let mut exe = pe::Executable::parse(bytes)
        .map_err(|e| PackageError::Bundle(format!("{}: {e}", path.display())))?;
    exe.set_windowed();
    let kept = exe.has_resources();
    if !kept {
        exe.add_icon(&icon.pngs(&icon::WINDOWS_SIZES)?)
            .map_err(|e| PackageError::Bundle(format!("{}: {e}", path.display())))?;
    }
    write(path, &exe.into_bytes())?;
    Ok(kept.then(|| "the player already has resources, so its icon wasn't changed".to_owned()))
}

/// Writes the `.app`'s `Info.plist` and icon.
fn finish_app(
    out: &Path,
    plan: &Plan,
    app: &plist::AppInfo,
    icon: &Icon,
) -> Result<(), PackageError> {
    let contents = out.join(&plan.root).join("Contents");
    write(&contents.join("Info.plist"), app.to_plist().as_bytes())?;
    write(&out.join(&plan.data).join(plist::ICON_FILE), &icon.icns()?)
}

fn make_parent(path: &Path) -> Result<(), PackageError> {
    match path.parent() {
        Some(parent) => std::fs::create_dir_all(parent).map_err(|e| io(parent, e)),
        None => Ok(()),
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), PackageError> {
    make_parent(path)?;
    std::fs::write(path, bytes).map_err(|e| io(path, e))
}

#[cfg(test)]
mod tests;
