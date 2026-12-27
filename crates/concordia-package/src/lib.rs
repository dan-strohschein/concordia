//! Packaging a game (M19, ADR-0400): the cook (19.3) gathers the derived data a game loads, and
//! the chunked pack (19.4) holds it, content-addressed and compressed per entry, behind a text
//! `package.ron`. Platform bundles, third-party notices and the asset licence report (19.8) wrap
//! that for each platform. A packaged game reads its assets through [`concordia_assets::PackSource`] over
//! a [`PackSet`], and never imports.

mod bundle;
mod code;
mod cook;
mod error;
mod native;
mod notices;
mod pack;
mod package;
mod plugins;
mod shaders;
mod ship;

pub use bundle::{PackageOptions, Packaged, backend_name, package_project};
pub use code::{CODE_INDEX, CodeIndex, PLUGIN_PREFIX, PackedCode, SCRIPT_PREFIX};
pub use cook::{CookContributor, Cooked, Reach, ScriptEffect, cook};
pub use error::PackageError;
pub use native::{NativeCode, PlayerBuild};
pub use notices::{
    NOTICES_FILE, generate_notices, player_notices, player_notices_path, write_player_notices,
};
pub use pack::{
    Entries, Hash, LOOSE_INDEX, LoosePack, PACK_EXTENSION, Pack, PackFile, PackSet, check_name,
    hash, pack_bytes, write_loose, write_pack,
};
pub use package::{
    BASE_PACK, ENGINE_VERSION, Layout, PACKAGE_FILE, PACKAGE_FORMAT, PackageManifest, open_package,
    unpack_files, write_pack_as, write_package,
};
pub use shaders::{SHADER_PREFIX, ShaderContributor, shader_entry};
pub use ship::{
    ASSET_LICENCES_FILE, AssetLicence, AssetLicences, Bundle, BundleOptions, bundle_project,
};
