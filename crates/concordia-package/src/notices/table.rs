//! `notices/notices.toml`: the vendored libraries, and the texts of crates published without one.

use serde::Deserialize;

use super::metadata::Package;
use crate::error::PackageError;

/// The table, embedded: it belongs to this version of the engine.
const TABLE: &str = include_str!("../../notices/notices.toml");

/// The checked-in licence texts, by file name.
const TEXTS: &[(&str, &str)] = &[
    ("dasp.txt", include_str!("../../notices/texts/dasp.txt")),
    ("gilrs.txt", include_str!("../../notices/texts/gilrs.txt")),
    (
        "objc2-mads-marquart.txt",
        include_str!("../../notices/texts/objc2-mads-marquart.txt"),
    ),
    (
        "objc2-steven-sheldon.txt",
        include_str!("../../notices/texts/objc2-steven-sheldon.txt"),
    ),
    ("taffy.txt", include_str!("../../notices/texts/taffy.txt")),
    ("yasna.txt", include_str!("../../notices/texts/yasna.txt")),
];

/// Third-party source in the engine's repository.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Vendored {
    /// The workspace crate that links it.
    #[serde(rename = "crate")]
    pub(super) links: String,
    pub(super) name: String,
    pub(super) version: String,
    pub(super) license: String,
    /// Its folder, relative to the repository.
    pub(super) dir: String,
}

/// The licence text of crates published without one.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Supplied {
    crates: Vec<String>,
    license: String,
    /// The crate of the same project whose texts apply.
    pub(super) from_crate: Option<String>,
    /// Files in `notices/texts/`.
    #[serde(default)]
    file: Vec<String>,
    /// Where the text came from.
    pub(super) source: String,
}

impl Supplied {
    /// Whether this entry covers `package`: its name, and the licence it declares.
    fn covers(&self, package: &Package) -> bool {
        let named = self.crates.iter().any(|c| match c.strip_suffix('*') {
            Some(prefix) => package.name.starts_with(prefix),
            None => *c == package.name,
        });
        named && package.license.as_deref() == Some(self.license.as_str())
    }

    /// The checked-in texts this entry names.
    pub(super) fn texts(&self) -> Result<Vec<&'static str>, PackageError> {
        self.file
            .iter()
            .map(|file| {
                TEXTS
                    .iter()
                    .find(|(name, _)| name == file)
                    .map(|(_, text)| *text)
                    .ok_or_else(|| {
                        PackageError::Notices(format!(
                            "notices.toml names an unknown text {file:?}"
                        ))
                    })
            })
            .collect()
    }
}

/// The parsed table.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Table {
    pub(super) vendored: Vec<Vendored>,
    text: Vec<Supplied>,
}

impl Table {
    /// The engine's table.
    pub(super) fn read() -> Result<Self, PackageError> {
        toml::from_str(TABLE).map_err(|e| PackageError::Notices(format!("notices.toml: {e}")))
    }

    /// The entry supplying `package`'s text.
    pub(super) fn supplied(&self, package: &Package) -> Option<&Supplied> {
        self.text.iter().find(|t| t.covers(package))
    }
}
