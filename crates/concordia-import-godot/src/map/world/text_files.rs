//! The game's own text files (M21 21.36): files in a custom text format (quests, dialogue)
//! that scripts read with `FileAccess`, imported as `Text` assets copied as is. A file is
//! imported when a script names it or its folder in a `"res://…"` literal (the root aside), or
//! when an export preset's `include_filter` (Godot's list of non-resource files to ship)
//! matches it; engine and asset formats are left to their own importers.

use std::path::Path;

use concordia_interchange::{
    IxAssetKind, IxDocument, ReportCategory, ReportEntry, Severity, SourceRef,
};

use super::super::project_mapper::{ProjectMapper, ProjectView};
use super::super::value::{file_asset, file_id};
use crate::res_path::ResPath;
use crate::uid::project_files;

/// The largest text file imported (the size scripts may read, 16 MiB).
const MAX_BYTES: u64 = concordia_assets::MAX_TEXT_BYTES;

/// Extensions Godot or another importer owns: never text assets.
const OWNED: &[&str] = &[
    "tscn",
    "tres",
    "scn",
    "res",
    "gd",
    "gdshader",
    "gdshaderinc",
    "import",
    "uid",
    "godot",
    "cfg",
    "png",
    "jpg",
    "jpeg",
    "webp",
    "svg",
    "bmp",
    "tga",
    "exr",
    "hdr",
    "ktx",
    "dds",
    "glb",
    "gltf",
    "fbx",
    "obj",
    "blend",
    "dae",
    "ogg",
    "wav",
    "mp3",
    "flac",
    "ttf",
    "otf",
    "woff",
    "woff2",
    "fnt",
    "translation",
    "csv",
];

/// Imports the text files the project's scripts and export presets name.
pub(crate) struct TextFiles;

impl ProjectMapper for TextFiles {
    fn name(&self) -> &'static str {
        "text_files"
    }

    fn map(&self, project: &ProjectView<'_>, doc: &mut IxDocument) {
        let root = project.root;
        let files: Vec<ResPath> = project_files(root)
            .files
            .iter()
            .filter_map(|f| ResPath::from_fs(root, f))
            .collect();
        let named = script_paths(root, &files);
        let filters = include_filters(root);
        for path in &files {
            let rel = path.relative();
            if !is_candidate(rel) || doc.assets.iter().any(|a| a.path == rel) {
                continue;
            }
            let wanted = named.iter().any(|n| names(n, rel)) || filters.is_match(rel);
            if !wanted {
                continue;
            }
            match text_problem(&path.to_fs(root)) {
                None => doc.assets.push(file_asset(path, IxAssetKind::Text)),
                Some(why) => doc.report.push(skipped(path, why)),
            }
        }
        doc.assets.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
    }
}

/// Whether a file's extension leaves it to be a text asset.
fn is_candidate(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => {
            !OWNED.contains(&ext.to_ascii_lowercase().as_str())
        }
        _ => false,
    }
}

/// Whether script literal `named` (a project-relative path) is `rel` or a folder holding it.
fn names(named: &str, rel: &str) -> bool {
    !named.is_empty()
        && (named == rel
            || rel
                .strip_prefix(named)
                .is_some_and(|rest| rest.starts_with('/')))
}

/// Every `"res://…"` literal in the project's scripts, as project-relative paths (no slashes at
/// the end; the root is left out).
fn script_paths(root: &Path, files: &[ResPath]) -> Vec<String> {
    let mut out: Vec<String> = files
        .iter()
        .filter(|f| f.relative().ends_with(".gd"))
        .filter_map(|f| std::fs::read_to_string(f.to_fs(root)).ok())
        .flat_map(|src| res_literals(&src))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The `res://` string literals in GDScript source.
fn res_literals(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for quote in ['"', '\''] {
        let mut rest = src;
        let open = format!("{quote}res://");
        while let Some(at) = rest.find(&open) {
            let tail = &rest[at + open.len()..];
            let end = tail.find([quote, '\n']).unwrap_or(tail.len());
            let path = tail[..end].trim_end_matches('/');
            if !path.is_empty() && !path.contains("..") {
                out.push(path.to_owned());
            }
            rest = &tail[end..];
        }
    }
    out
}

/// The export presets' `include_filter` patterns (`*.qst, story/*`), matched against
/// project-relative paths and file names.
fn include_filters(root: &Path) -> globset::GlobSet {
    let mut set = globset::GlobSetBuilder::new();
    let text = std::fs::read_to_string(root.join("export_presets.cfg")).unwrap_or_default();
    let doc = crate::text::parse_document(&text).ok();
    let patterns = doc
        .iter()
        .flat_map(|d| &d.sections)
        .flat_map(|s| &s.properties)
        .filter(|p| p.key == "include_filter")
        .filter_map(|p| p.value.as_str())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .filter(|p| !p.is_empty());
    for pattern in patterns {
        let pattern = pattern.trim_start_matches("res://");
        for p in [pattern.to_owned(), format!("**/{pattern}")] {
            if let Ok(glob) = globset::Glob::new(&p) {
                set.add(glob);
            }
        }
    }
    set.build().unwrap_or_else(|_| globset::GlobSet::empty())
}

/// Why `file` can't be a text asset, if it can't.
fn text_problem(file: &Path) -> Option<String> {
    let size = match std::fs::metadata(file) {
        Ok(m) => m.len(),
        Err(e) => return Some(e.to_string()),
    };
    if size > MAX_BYTES {
        return Some(format!(
            "it is {size} bytes, over the {MAX_BYTES} a script may read"
        ));
    }
    match std::fs::read(file) {
        Ok(bytes) if bytes.contains(&0) => Some("it holds binary data".into()),
        Ok(bytes) => std::str::from_utf8(&bytes)
            .err()
            .map(|_| "it is not UTF-8 text".into()),
        Err(e) => Some(e.to_string()),
    }
}

fn skipped(path: &ResPath, why: String) -> ReportEntry {
    ReportEntry::new(
        Severity::Dropped,
        ReportCategory::Asset,
        SourceRef {
            file: file_id(path).to_string(),
            object: String::new(),
            property_path: String::new(),
        },
        "text_file",
        format!("a script or export filter names this file, but {why}; it is not imported"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_name_files_and_folders_but_not_the_root() {
        let src =
            "const A := \"res://story/quests\"\nvar b = 'res://x/y.qst'\nvar c = \"res://\"\n";
        assert_eq!(res_literals(src), vec!["story/quests", "x/y.qst"]);
        assert!(names("story/quests", "story/quests/a.qst"));
        assert!(!names("story/quest", "story/quests/a.qst"));
        assert!(names("x/y.qst", "x/y.qst"));
    }

    #[test]
    fn engine_and_asset_formats_are_not_text_assets() {
        assert!(is_candidate("story/a.qst") && is_candidate("d/x.dlg") && is_candidate("n.json"));
        assert!(!is_candidate("a.tres") && !is_candidate("b.PNG") && !is_candidate("c.gd"));
        assert!(!is_candidate(".hidden") && !is_candidate("noext"));
    }
}
