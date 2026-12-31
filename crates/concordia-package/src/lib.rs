//! Packaging a game (M19, ADR-0400): the cook (19.3) gathers the derived data a game loads, and
//! the chunked pack (19.4) holds it, content-addressed and compressed per entry, behind a text
//! `package.ron`. Platform bundles, third-party notices and the asset licence report (19.8) wrap
//! that for each platform. [`Packager`] (19.9) is the one way the CLI, the Engine API and the editor
//! package a project, and writes a [`PackageReport`]. A packaged game reads its assets through [`concordia_assets::PackSource`] over
//! a [`PackSet`], and never imports.

#[cfg(feature = "cook")]
mod bundle;
mod code;
#[cfg(feature = "cook")]
mod cook;
#[cfg(feature = "cook")]
mod engine;
mod error;
#[cfg(feature = "cook")]
mod native;
#[cfg(feature = "cook")]
mod notices;
mod pack;
mod package;
#[cfg(feature = "cook")]
mod packager;
#[cfg(feature = "cook")]
mod plugins;
#[cfg(feature = "cook")]
mod program;
#[cfg(feature = "cook")]
mod report;
#[cfg(feature = "cook")]
mod shaders;
#[cfg(feature = "cook")]
mod ship;
#[cfg(feature = "cook")]
mod stock;

#[cfg(feature = "cook")]
pub use bundle::{PackageOptions, Packaged, backend_name, package_project};
pub use code::{CODE_INDEX, CodeIndex, PLUGIN_PREFIX, PackedCode, SCRIPT_PREFIX};
#[cfg(feature = "cook")]
pub use cook::{ContributeError, CookContributor, Cooked, Reach, ScriptEffect, cook};
#[cfg(feature = "cook")]
pub use engine::{
    PackageBuild, PackageBuildParams, PackageBuildResult, PackageModule, PackageReportCall,
    PackageReportParams, PackageReportResult, RunningPackage,
};
pub use error::{MissingVariant, PackageError};
#[cfg(feature = "cook")]
pub use native::{NativeCode, PlayerBuild, engine_checkout};
#[cfg(feature = "cook")]
pub use notices::{
    NOTICES_FILE, generate_notices, player_notices, player_notices_path, write_player_notices,
};
pub use pack::{
    Entries, Hash, LOOSE_INDEX, LoosePack, PACK_EXTENSION, Pack, PackFile, PackSet, StoredBlob,
    check_name, hash, pack_bytes, write_loose, write_pack,
};
pub use package::{
    BASE_PACK, ENGINE_VERSION, Layout, NO_BACKEND, PACKAGE_FILE, PACKAGE_FORMAT, PackageManifest,
    PlayerInfo, open_package, unpack_files, write_pack_as, write_package,
};
#[cfg(feature = "cook")]
pub use packager::{AssetOpener, DEFAULT_OUT, PackageRequest, Packager};
#[cfg(feature = "cook")]
pub use program::Program;
#[cfg(feature = "cook")]
pub use report::{KindSize, PACKAGE_REPORT_FILE, PackageReport};
#[cfg(feature = "cook")]
pub use shaders::{SHADER_PREFIX, ShaderContributor, shader_entry};
#[cfg(feature = "cook")]
pub use ship::{
    ASSET_LICENCES_FILE, AssetLicence, AssetLicences, Bundle, BundleOptions, bundle_project,
};
#[cfg(feature = "cook")]
pub use stock::{PLAYER_DIR_ENV, StockPlayer};
