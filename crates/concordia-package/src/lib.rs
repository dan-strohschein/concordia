//! Packaging a game (M19, ADR-0400): the cook (19.3) gathers the derived data a game loads, and
//! the chunked pack (19.4) holds it, content-addressed and compressed per entry, behind a text
//! `package.ron`. A packaged game reads its assets through [`concordia_assets::PackSource`] over
//! a [`PackSet`], and never imports.

mod cook;
mod error;
mod pack;
mod package;

pub use cook::{CookContributor, Cooked, Reach, cook};
pub use error::PackageError;
pub use pack::{
    Entries, Hash, LOOSE_INDEX, LoosePack, PACK_EXTENSION, Pack, PackFile, PackSet, check_name,
    hash, pack_bytes, write_loose, write_pack,
};
pub use package::{
    BASE_PACK, ENGINE_VERSION, Layout, PACKAGE_FILE, PACKAGE_FORMAT, PackageManifest, open_package,
    write_pack_as, write_package,
};
