//! The asset licence report: where each shipped asset and file came from and its licence, as the
//! project records it. Made at package time, since the pack keeps no sources or sidecars. It reads:
//!
//! 1. licence tables: a Markdown licence file (`assets/LICENSE.md`) with `File`, `Source` and
//!    `License` columns, files named relative to it;
//! 2. sidecar provenance, for generated files (the provider and seed, never the request);
//! 3. import reports: `license-report.ron` beside what `concordia import` wrote;
//! 4. any licence file in a folder above the asset.
//!
//! The licence files' texts ship too. An asset nothing speaks for is listed as such.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use concordia_assets::Sidecar;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cook::Reach;
use crate::error::{PackageError, io};
use crate::notices::is_licence;

/// The report's file name in a bundle.
pub const ASSET_LICENCES_FILE: &str = "ASSET-LICENSES.md";

/// What `concordia import` calls its licence report (`concordia-interchange`).
const IMPORT_REPORT: &str = "license-report.ron";

/// What is known about one shipped asset or file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AssetLicence {
    /// Its licence as the project states it (none: not stated).
    pub licence: Option<String>,
    /// Where it came from.
    pub source: Option<String>,
    /// The project file that says so.
    pub stated_in: Option<String>,
}

/// The licence of everything a package ships.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AssetLicences {
    /// Every imported asset, by project path.
    pub assets: BTreeMap<String, AssetLicence>,
    /// Every other project file that ships (scenes, templates, graphs), by project path.
    pub files: BTreeMap<String, AssetLicence>,
    /// Content brought in by an importer: the import report, and its lines.
    pub imports: BTreeMap<String, Vec<String>>,
    /// The licence files that cover shipped content, and their texts.
    pub documents: BTreeMap<String, String>,
}

/// The report for what the cook of the project at `root` reached.
pub(super) fn report(root: &Path, reach: &Reach) -> Result<AssetLicences, PackageError> {
    let mut project = Records::new(root);
    let mut report = AssetLicences::default();
    for asset in reach.assets.assets.values() {
        let licence = project.licence(&asset.path)?;
        report.assets.insert(asset.path.clone(), licence);
    }
    for file in &reach.files {
        let licence = project.licence(file)?;
        report.files.insert(file.clone(), licence);
    }
    for (name, folder) in project.used {
        let Some(record) = project.folders.get(&folder) else {
            continue;
        };
        if let Some(text) = record.documents.get(&name) {
            report.documents.insert(join(&folder, &name), text.clone());
        } else {
            report
                .imports
                .insert(join(&folder, &name), record.imported.clone());
        }
    }
    Ok(report)
}

impl AssetLicences {
    /// The assets with no stated licence.
    pub fn unstated(&self) -> impl Iterator<Item = &str> {
        self.assets
            .iter()
            .filter(|(_, l)| l.licence.is_none())
            .map(|(path, _)| path.as_str())
    }

    /// A warning naming the assets with no stated licence, if there are any.
    pub(super) fn warning(&self) -> Option<String> {
        let unstated: Vec<&str> = self.unstated().collect();
        (!unstated.is_empty()).then(|| {
            format!(
                "{} shipped assets state no licence (add them to a LICENSE.md table): {}",
                unstated.len(),
                unstated.join(", ")
            )
        })
    }

    /// The report for people.
    pub fn to_markdown(&self, game: &str) -> String {
        let mut out = format!(
            "# Asset licences: {}\n\nThe content this game ships, and the licence its project \
             records for each file.\n",
            cell(game)
        );
        write_table(&mut out, "Assets", &self.assets);
        write_table(&mut out, "Scenes and data", &self.files);
        for (report, lines) in &self.imports {
            let _ = writeln!(out, "\n## Imported content (`{report}`)\n");
            for line in lines {
                let _ = writeln!(out, "- {line}");
            }
        }
        for (path, text) in &self.documents {
            let _ = writeln!(out, "\n## `{path}`\n");
            // Indented, so the text's own headings and tables stay part of it.
            for line in text.lines() {
                let _ = writeln!(out, "{}", format!("    {line}").trim_end());
            }
        }
        out
    }
}

fn write_table(out: &mut String, title: &str, rows: &BTreeMap<String, AssetLicence>) {
    let _ = writeln!(
        out,
        "\n## {title}\n\n| File | Licence | Source | Stated in |\n|---|---|---|---|"
    );
    for (path, l) in rows {
        let text = |value: &Option<String>, none: &str| cell(value.as_deref().unwrap_or(none));
        let _ = writeln!(
            out,
            "| `{path}` | {} | {} | {} |",
            text(&l.licence, "not stated"),
            text(&l.source, ""),
            text(&l.stated_in, "")
        );
    }
}

/// `text` as one Markdown table cell.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

fn join(folder: &str, name: &str) -> String {
    match folder.is_empty() {
        true => name.to_owned(),
        false => format!("{folder}/{name}"),
    }
}

/// The licence records of one project folder.
#[derive(Debug, Clone, Default)]
struct FolderRecords {
    /// Table rows by file, relative to the folder, and the document each is in.
    rows: BTreeMap<String, (AssetLicence, String)>,
    /// Licence files and their texts.
    documents: BTreeMap<String, String>,
    /// The import report's lines (empty: no report).
    imported: Vec<String>,
}

/// A project's licence records, read folder by folder as assets ask for them.
struct Records<'a> {
    root: &'a Path,
    folders: BTreeMap<String, FolderRecords>,
    /// The records that covered something: file name and folder.
    used: BTreeSet<(String, String)>,
}

impl<'a> Records<'a> {
    fn new(root: &'a Path) -> Self {
        Self {
            root,
            folders: BTreeMap::new(),
            used: BTreeSet::new(),
        }
    }

    /// What the project says about the file `rel`: the nearest folder above it with a table row
    /// for it, an import report or a licence file, after what its sidecar says made it.
    fn licence(&mut self, rel: &str) -> Result<AssetLicence, PackageError> {
        let generated = self.generated_by(rel);
        let mut found = AssetLicence::default();
        let mut folder = rel;
        while !folder.is_empty() {
            folder = folder.rsplit_once('/').map_or("", |(parent, _)| parent);
            let name = rel[folder.len()..].trim_start_matches('/');
            if let Some(licence) = self.in_folder(folder, name)? {
                found = licence;
                break;
            }
        }
        found.source = found.source.or(generated);
        Ok(found)
    }

    /// What `folder`'s own records say about the file `name` below it.
    fn in_folder(
        &mut self,
        folder: &str,
        name: &str,
    ) -> Result<Option<AssetLicence>, PackageError> {
        if !self.folders.contains_key(folder) {
            let records = FolderRecords::read(&self.root.join(folder))?;
            self.folders.insert(folder.to_owned(), records);
        }
        let records = &self.folders[folder];
        let stated_in = |file: &str| Some(join(folder, file));
        let (licence, file) = if let Some((row, document)) = records.rows.get(name) {
            let row = AssetLicence {
                stated_in: stated_in(document),
                ..row.clone()
            };
            (row, document.clone())
        } else if !records.imported.is_empty() {
            let licence = AssetLicence {
                licence: Some("see the import's report".into()),
                source: Some("imported".into()),
                stated_in: stated_in(IMPORT_REPORT),
            };
            (licence, IMPORT_REPORT.to_owned())
        } else if let Some(document) = records.documents.keys().next() {
            // A table that lists other files doesn't cover this one.
            let covers = records.rows.is_empty();
            let licence = AssetLicence {
                licence: covers.then(|| format!("see {}", join(folder, document))),
                source: None,
                stated_in: covers.then(|| join(folder, document)),
            };
            (licence, document.clone())
        } else {
            return Ok(None);
        };
        self.used.insert((file, folder.to_owned()));
        Ok(Some(licence))
    }

    /// The generator that made `rel`, from its sidecar.
    fn generated_by(&self, rel: &str) -> Option<String> {
        let sidecar = Sidecar::path_for(&self.root.join(rel));
        let made = Sidecar::read(&sidecar).ok()?.provenance?;
        Some(format!(
            "generated by the {:?} provider, version {}, seed {}",
            made.provider, made.provider_version, made.seed
        ))
    }
}

impl FolderRecords {
    /// The records directly in `dir` (none when it can't be listed).
    fn read(dir: &Path) -> Result<Self, PackageError> {
        let mut records = Self::default();
        let Ok(listing) = std::fs::read_dir(dir) else {
            return Ok(records);
        };
        for entry in listing {
            let entry = entry.map_err(|e| io(dir, e))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let text = || std::fs::read_to_string(&path).map_err(|e| io(&path, e));
            if name == IMPORT_REPORT {
                records.imported = import_lines(&text()?)
                    .map_err(|e| PackageError::Bundle(format!("{}: {e}", path.display())))?;
            } else if is_licence(Path::new(&name)) && name != "license-report.md" {
                records.documents.insert(name, text()?);
            }
        }
        for (name, text) in &records.documents {
            for (file, row) in table_rows(text) {
                records.rows.insert(file, (row, name.clone()));
            }
        }
        Ok(records)
    }
}

/// The rows of `text`'s Markdown tables with a `File` and a `License` column, by file.
fn table_rows(text: &str) -> Vec<(String, AssetLicence)> {
    let mut rows = Vec::new();
    let mut columns: Option<(usize, usize, Option<usize>)> = None;
    for line in text.lines() {
        let line = line.trim();
        if !line.starts_with('|') {
            columns = None;
            continue;
        }
        let cells: Vec<&str> = line
            .trim_matches('|')
            .split('|')
            .map(|c| c.trim().trim_matches('`'))
            .collect();
        let Some((file, licence, source)) = columns else {
            let find = |names: &[&str]| {
                cells
                    .iter()
                    .position(|c| names.contains(&c.to_lowercase().as_str()))
            };
            columns = find(&["file"])
                .zip(find(&["license", "licence"]))
                .map(|(file, licence)| (file, licence, find(&["source"])));
            continue;
        };
        let get = |i: usize| {
            cells
                .get(i)
                .filter(|c| !c.is_empty() && !c.starts_with("---"))
                .map(|c| (*c).to_owned())
        };
        if let (Some(file), Some(licence)) = (get(file), get(licence)) {
            let row = AssetLicence {
                licence: Some(licence),
                source: source.and_then(get),
                stated_in: None,
            };
            rows.push((file, row));
        }
    }
    rows
}

/// The part of an import's licence report that ships: each subject and its origin. Its evidence
/// (unread here) stays behind, since it can quote the author's notes (an order number).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
struct ImportReport {
    entries: Vec<ImportEntry>,
    importer: Value,
    notice: Value,
    schema_version: Value,
    source: Value,
    summary: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
struct ImportEntry {
    asset: String,
    origin: ImportOrigin,
    evidence: Value,
    implications: Value,
    key: Value,
}

/// `concordia_interchange::LicenseOrigin`, which a player may not link.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
enum ImportOrigin {
    UserDeclared {
        license: String,
    },
    FabOrMarketplace {
        hint: String,
    },
    EpicSampleOrStarter,
    UnrealEngineContent,
    GodotAddon {
        name: String,
        license_file: Option<String>,
    },
    GodotAssetLibrary {
        name: String,
        author: Option<String>,
        version: Option<String>,
    },
    Unknown,
}

/// One line per entry of the import report `text`.
fn import_lines(text: &str) -> Result<Vec<String>, String> {
    let report: ImportReport = concordia_scene::read_document(text).map_err(|e| e.to_string())?;
    Ok(report
        .entries
        .iter()
        .map(|e| format!("`{}`: {}", e.asset, origin_text(&e.origin)))
        .collect())
}

fn origin_text(origin: &ImportOrigin) -> String {
    match origin {
        ImportOrigin::UserDeclared { license } => license.clone(),
        ImportOrigin::FabOrMarketplace { .. } => "from Fab or the Unreal Marketplace".into(),
        ImportOrigin::EpicSampleOrStarter => "from an Epic sample or starter pack".into(),
        ImportOrigin::UnrealEngineContent => "Unreal Engine content".into(),
        ImportOrigin::GodotAddon { name, license_file } => match license_file {
            Some(file) => format!("Godot addon {name:?}, licence in {file}"),
            None => format!("Godot addon {name:?}, no licence file"),
        },
        ImportOrigin::GodotAssetLibrary { name, author, .. } => match author {
            Some(author) => format!("Godot plugin {name:?} by {author}"),
            None => format!("Godot plugin {name:?}"),
        },
        ImportOrigin::Unknown => "licence not stated".into(),
    }
}
