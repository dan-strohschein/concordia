//! From a dependency tree to the components a notices file lists.

use std::path::{Path, PathBuf};

use super::metadata::Package;
use super::scan::{font_folders, licence_files};
use super::table::Table;
use crate::error::{PackageError, io};

/// The crate whose folder locates the engine's repository.
const ENGINE_CRATE: &str = "concordia-runtime";

/// One licence text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Text {
    /// Its file, relative to the component (`LICENSE-MIT`).
    pub(super) file: String,
    pub(super) body: String,
}

impl Text {
    /// `body` with `\n` line ends and no trailing space, so equal texts compare equal.
    pub(super) fn new(file: impl Into<String>, body: &str) -> Self {
        let lines: Vec<&str> = body.lines().map(str::trim_end).collect();
        Self {
            file: file.into(),
            body: lines.join("\n").trim_matches('\n').to_owned(),
        }
    }
}

/// Something a player holds, and its licence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Component {
    pub(super) name: String,
    pub(super) version: String,
    /// The SPDX expression it declares.
    pub(super) license: String,
    pub(super) url: Option<String>,
    pub(super) texts: Vec<Text>,
}

/// The components of the tree `packages`: the engine, its vendored libraries and fonts, and every
/// other crate. An error names everything with no licence text.
pub(super) fn components(packages: &[Package]) -> Result<Vec<Component>, PackageError> {
    let table = Table::read()?;
    let engine = engine_root(packages)?;
    let (mut found, mut missing) = (vec![engine_component(packages, &engine)?], Vec::new());
    for package in packages {
        let result = match (&package.source, package.dir().starts_with(&engine)) {
            (None, true) => engine_crate(package, &engine, &table),
            (None, false) => game_crate(package),
            (Some(_), _) => external_crate(package, packages, &table).map(|c| vec![c]),
        };
        match result {
            Ok(more) => found.extend(more),
            Err(PackageError::Notices(what)) => missing.push(what),
            Err(e) => return Err(e),
        }
    }
    match missing.is_empty() {
        true => Ok(found),
        false => Err(PackageError::Notices(missing.join("; "))),
    }
}

/// The repository folder of the engine the tree links.
fn engine_root(packages: &[Package]) -> Result<PathBuf, PackageError> {
    packages
        .iter()
        .find(|p| p.name == ENGINE_CRATE && p.source.is_none())
        .and_then(|p| p.dir().ancestors().nth(2))
        .map(Path::to_owned)
        .ok_or_else(|| PackageError::Notices(format!("the player doesn't link {ENGINE_CRATE}")))
}

fn engine_component(packages: &[Package], root: &Path) -> Result<Component, PackageError> {
    let runtime = packages.iter().find(|p| p.name == ENGINE_CRATE);
    let texts = ["LICENSE-MIT", "LICENSE-APACHE"]
        .iter()
        .map(|file| read_text(root, Path::new(file)))
        .collect::<Result<_, _>>()?;
    Ok(Component {
        name: "Concordia engine".into(),
        version: runtime.map(|p| p.version.clone()).unwrap_or_default(),
        license: "MIT OR Apache-2.0".into(),
        url: runtime.and_then(|p| p.repository.clone()),
        texts,
    })
}

/// What an engine crate brings besides engine code: the library it vendors and its fonts.
fn engine_crate(
    package: &Package,
    engine: &Path,
    table: &Table,
) -> Result<Vec<Component>, PackageError> {
    let mut found = fonts(package)?;
    let vendored: Vec<_> = table
        .vendored
        .iter()
        .filter(|v| v.links == package.name)
        .collect();
    let third_party =
        package.name.ends_with("-sys") || package.dir().starts_with(engine.join("third_party"));
    if third_party && vendored.is_empty() {
        return Err(no_text(&package.label(), "add it to notices/notices.toml"));
    }
    for library in vendored {
        let texts = own_texts(&engine.join(&library.dir))?;
        if texts.is_empty() {
            return Err(no_text(&library.name, &format!("none in {}", library.dir)));
        }
        found.push(Component {
            name: library.name.clone(),
            version: library.version.clone(),
            license: library.license.clone(),
            url: None,
            texts,
        });
    }
    Ok(found)
}

/// The fonts in `package`'s folder; a folder of fonts must hold their licence.
fn fonts(package: &Package) -> Result<Vec<Component>, PackageError> {
    font_folders(package.dir())?
        .into_iter()
        .map(|(folder, licences)| {
            let name = format!("Fonts in {} ({})", package.name, slashes(&folder));
            if licences.is_empty() {
                return Err(no_text(&name, "put it beside them"));
            }
            Ok(Component {
                name,
                version: String::new(),
                license: "OFL-1.1".into(),
                url: None,
                texts: read_texts(package.dir(), &licences)?,
            })
        })
        .collect()
}

/// A path crate outside the engine: the game's own code when it declares no licence, else a
/// library that needs its text.
fn game_crate(package: &Package) -> Result<Vec<Component>, PackageError> {
    let texts = package_texts(package)?;
    match (texts.is_empty(), &package.license) {
        (true, None) => Ok(Vec::new()),
        (true, Some(license)) => Err(no_text(
            &package.label(),
            &format!("it declares {license:?}"),
        )),
        (false, _) => Ok(vec![component(package, texts)]),
    }
}

/// A crate from a registry or repository.
fn external_crate(
    package: &Package,
    packages: &[Package],
    table: &Table,
) -> Result<Component, PackageError> {
    let mut texts = package_texts(package)?;
    if !has_own_text(package, &texts) {
        let supplied = table
            .supplied(package)
            .ok_or_else(|| no_text(&package.label(), "add it to notices/notices.toml"))?;
        texts.extend(supplied_texts(package, packages, supplied)?);
    }
    Ok(component(package, texts))
}

/// Whether one of `texts` covers the whole crate: a file at its root, or its `license-file`.
/// Nested ones cover what the crate bundles.
fn has_own_text(package: &Package, texts: &[Text]) -> bool {
    package.license_file.is_some() || texts.iter().any(|t| !t.file.contains('/'))
}

fn supplied_texts(
    package: &Package,
    packages: &[Package],
    supplied: &super::table::Supplied,
) -> Result<Vec<Text>, PackageError> {
    let mut texts: Vec<Text> = supplied
        .texts()?
        .into_iter()
        .map(|t| Text::new(supplied.source.clone(), t))
        .collect();
    if let Some(sibling) = &supplied.from_crate {
        let sibling = packages
            .iter()
            .find(|p| p.name == *sibling && p.license == package.license)
            .or_else(|| packages.iter().find(|p| p.name == *sibling));
        if let Some(sibling) = sibling {
            texts.extend(own_texts(sibling.dir())?);
        }
    }
    match texts.is_empty() {
        true => Err(no_text(&package.label(), "notices.toml supplies none")),
        false => Ok(texts),
    }
}

fn component(package: &Package, texts: Vec<Text>) -> Component {
    Component {
        name: package.name.clone(),
        version: package.version.clone(),
        license: package
            .license
            .clone()
            .unwrap_or_else(|| "see its text".into()),
        url: package.repository.clone(),
        texts,
    }
}

/// Every licence text in `package`'s folder, and its `license-file`.
fn package_texts(package: &Package) -> Result<Vec<Text>, PackageError> {
    let mut files = licence_files(package.dir())?;
    if let Some(file) = package.license_file.as_ref().filter(|f| !files.contains(f)) {
        files.push(file.clone());
    }
    read_texts(package.dir(), &files)
}

/// The licence texts at the root of `dir`.
fn own_texts(dir: &Path) -> Result<Vec<Text>, PackageError> {
    let files: Vec<PathBuf> = licence_files(dir)?
        .into_iter()
        .filter(|f| f.components().count() == 1)
        .collect();
    read_texts(dir, &files)
}

/// The non-empty texts of `files` in `dir`.
fn read_texts(dir: &Path, files: &[PathBuf]) -> Result<Vec<Text>, PackageError> {
    let mut texts = files
        .iter()
        .map(|f| read_text(dir, f))
        .collect::<Result<Vec<_>, _>>()?;
    texts.retain(|t| !t.body.is_empty());
    Ok(texts)
}

fn read_text(dir: &Path, file: &Path) -> Result<Text, PackageError> {
    let path = dir.join(file);
    let bytes = std::fs::read(&path).map_err(|e| io(&path, e))?;
    Ok(Text::new(slashes(file), &String::from_utf8_lossy(&bytes)))
}

fn slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn no_text(what: &str, hint: &str) -> PackageError {
    PackageError::Notices(format!("{what} has no licence text ({hint})"))
}
