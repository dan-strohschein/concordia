//! Third-party notices (M19 19.8): the licence of every crate, vendored library and bundled font
//! a player links, with their texts, from `cargo metadata` over its dependency tree.
//!
//! Generating needs Rust, so whoever builds a player to hand out writes the notices beside it
//! ([`write_player_notices`]); packaging then needs no toolchain. A crate or library with no
//! licence text is an error that names it, never left out.

mod collect;
mod metadata;
mod render;
mod scan;
mod table;

use std::path::{Path, PathBuf};

use crate::error::{PackageError, io};
use crate::program::Program;

pub(crate) use scan::is_licence;

/// The notices' file name in a bundle.
pub const NOTICES_FILE: &str = "THIRD-PARTY-NOTICES.txt";

/// What a player's file name gains to name the notices beside it.
const SIDECAR_SUFFIX: &str = ".notices.txt";

/// The package a stock player is built from.
const PLAYER_PACKAGE: &str = "concordia-player";

/// The notices for `package` as the Cargo workspace or manifest at `manifest` builds it for this
/// machine: every crate in its normal dependency tree, the engine, the libraries and fonts the
/// engine vendors, and the Rust standard library. Runs `cargo` and `rustc`.
pub fn generate_notices(manifest: &Path, package: &str) -> Result<String, PackageError> {
    let rust = metadata::Toolchain::of(manifest)?;
    let mut components = notices_for(manifest, package, rust.host())?;
    components.push(rust.standard_library()?);
    Ok(render::render(components))
}

/// The components `package` links for `target`, all but the standard library.
fn notices_for(
    manifest: &Path,
    package: &str,
    target: &str,
) -> Result<Vec<collect::Component>, PackageError> {
    let tree = metadata::closure(manifest, package, target)?;
    collect::components(&tree)
}

/// Where the notices of the player binary `player` sit: `<player>.notices.txt`.
pub fn player_notices_path(player: &Path) -> PathBuf {
    let mut name = player.as_os_str().to_owned();
    name.push(SIDECAR_SUFFIX);
    PathBuf::from(name)
}

/// Writes `notices` beside `player`, for a player that will be packaged without Rust.
pub fn write_player_notices(player: &Path, notices: &str) -> Result<PathBuf, PackageError> {
    if !render::is_notices(notices) {
        return Err(PackageError::Notices(
            "the text isn't from generate_notices".into(),
        ));
    }
    let path = player_notices_path(player);
    std::fs::write(&path, notices).map_err(|e| io(&path, e))?;
    Ok(path)
}

/// The notices of `program`'s binary `player`: those written beside it, else generated from the
/// engine workspace it was built in (a parent folder of `target/`).
pub fn player_notices(player: &Path, program: Program) -> Result<String, PackageError> {
    let path = player_notices_path(player);
    if path.is_file() {
        let text = std::fs::read_to_string(&path).map_err(|e| io(&path, e))?;
        return match render::is_notices(&text) {
            true => Ok(text),
            false => Err(PackageError::Notices(format!(
                "{} is not a notices file",
                path.display()
            ))),
        };
    }
    match engine_manifest(player) {
        Some(manifest) => generate_notices(&manifest, program.bin()),
        None => Err(no_notices(&path)),
    }
}

/// Checks, without generating anything, that [`player_notices`] has something to read or
/// generate for `player`.
pub(crate) fn check_player_notices(player: &Path) -> Result<(), PackageError> {
    let path = player_notices_path(player);
    match path.is_file() || engine_manifest(player).is_some() {
        true => Ok(()),
        false => Err(no_notices(&path)),
    }
}

fn no_notices(path: &Path) -> PackageError {
    PackageError::Notices(format!(
        "{} doesn't exist and the player isn't inside an engine checkout to generate it from; \
         whoever built the player must write its notices beside it",
        path.display()
    ))
}

/// The engine workspace manifest above `player`, if it was built in one.
fn engine_manifest(player: &Path) -> Option<PathBuf> {
    let player = std::path::absolute(player).ok()?;
    player
        .ancestors()
        .find(|dir| {
            dir.join("Cargo.toml").is_file() && dir.join("crates").join(PLAYER_PACKAGE).is_dir()
        })
        .map(|dir| dir.join("Cargo.toml"))
}

#[cfg(test)]
mod tests;
