//! Godot licence evidence (M5 5.13, ADR-0125): each `addons/<name>/` folder, its licence files
//! (first line quoted, never interpreted), its `plugin.cfg` metadata, and `project.godot`
//! settings that name credits or licences. Reads only; a file that can't be read is no evidence.

use std::path::Path;

use concordia_interchange::license::{
    Confidence, Evidence, EvidenceKind, LicenseFinding, LicenseOrigin,
};

use crate::project::ProjectSettings;
use crate::text::{Format, GodotVariant, PropertyList, emit_variant, parse_document};

/// File stems (upper case) that are licence files.
const LICENSE_STEMS: [&str; 4] = ["LICENSE", "LICENCE", "COPYING", "UNLICENSE"];
/// Setting-name words that point at credits or licences.
const CREDIT_WORDS: [&str; 5] = ["credit", "licen", "copyright", "attribution", "third_party"];
/// The longest quoted line in a detail.
const QUOTE_MAX: usize = 120;

/// Every piece of evidence in the project at `root`.
pub(crate) fn evidence(root: &Path) -> Vec<LicenseFinding> {
    let mut out = Vec::new();
    for name in addon_folders(root) {
        addon(root, &name, &mut out);
    }
    project_credits(root, &mut out);
    out
}

/// Folder names under `addons/`, sorted (hidden ones skipped).
fn addon_folders(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root.join("addons")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .collect();
    names.sort();
    names
}

fn addon(root: &Path, name: &str, out: &mut Vec<LicenseFinding>) {
    let subject = format!("godot:res://addons/{name}/");
    let mut push = |evidence: Evidence| {
        out.push(LicenseFinding {
            subject: subject.clone(),
            evidence,
        });
    };
    push(Evidence {
        kind: EvidenceKind::FolderName,
        detail: format!("the folder res://addons/{name}/ is where Godot keeps addons"),
        confidence: Confidence::Low,
        suggests: addon_origin(name, None),
    });
    let folder = root.join("addons").join(name);
    for file in license_files(&folder) {
        let res = format!("res://addons/{name}/{file}");
        let first = first_line(&folder.join(&file))
            .map(|l| format!(", first line {l:?}"))
            .unwrap_or_default();
        push(Evidence {
            kind: EvidenceKind::LicenseFile,
            detail: format!("{res}{first}"),
            confidence: Confidence::Medium,
            suggests: addon_origin(name, Some(res.clone())),
        });
    }
    if let Some(e) = plugin_cfg(&folder, name) {
        push(e);
    }
}

fn addon_origin(name: &str, license_file: Option<String>) -> LicenseOrigin {
    LicenseOrigin::GodotAddon {
        name: name.to_owned(),
        license_file,
    }
}

/// Licence files directly in `folder`, sorted.
fn license_files(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_license_file(n))
        .collect();
    files.sort();
    files
}

/// `LICENSE`, `LICENSE.md`, `licence.txt`, `COPYING`, `LICENSE-MIT`; not `license_notes.gd`.
fn is_license_file(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    LICENSE_STEMS
        .iter()
        .any(|s| stem == *s || stem.strip_prefix(s).is_some_and(|r| r.starts_with('-')))
}

/// The first non-empty line, shortened.
fn first_line(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(line.chars().take(QUOTE_MAX).collect())
}

/// `plugin.cfg`'s `[plugin]` name, author and version.
fn plugin_cfg(folder: &Path, name: &str) -> Option<Evidence> {
    let text = std::fs::read_to_string(folder.join("plugin.cfg")).ok()?;
    let doc = parse_document(&text).ok()?;
    let plugin = doc.section("plugin")?;
    let field = |key: &str| match plugin.properties.entry(key).map(|p| &p.value) {
        Some(GodotVariant::String(s)) if !s.trim().is_empty() => Some(s.clone()),
        _ => None,
    };
    let title = field("name").unwrap_or_else(|| name.to_owned());
    let (author, version) = (field("author"), field("version"));
    Some(Evidence {
        kind: EvidenceKind::PluginConfig,
        detail: format!(
            "res://addons/{name}/plugin.cfg: name {title:?}, author {}, version {} (plugin.cfg names no licence)",
            author
                .as_deref()
                .map_or("not given".into(), |a| format!("{a:?}")),
            version
                .as_deref()
                .map_or("not given".into(), |v| format!("{v:?}")),
        ),
        confidence: Confidence::Low,
        suggests: LicenseOrigin::GodotAssetLibrary {
            name: title,
            author,
            version,
        },
    })
}

/// Settings whose name mentions credits, licences or copyright.
fn project_credits(root: &Path, out: &mut Vec<LicenseFinding>) {
    let Some(settings) = std::fs::read_to_string(root.join("project.godot"))
        .ok()
        .and_then(|t| ProjectSettings::parse(&t).ok())
    else {
        return;
    };
    for section in &settings.text.sections {
        for p in &section.properties {
            let key = p.key.to_ascii_lowercase();
            if !CREDIT_WORDS.iter().any(|w| key.contains(w)) {
                continue;
            }
            let value: String = emit_variant(&p.value, Format::V4)
                .chars()
                .take(QUOTE_MAX)
                .collect();
            out.push(LicenseFinding {
                subject: "godot:res://project.godot".into(),
                evidence: Evidence {
                    kind: EvidenceKind::ProjectSetting,
                    detail: format!("{}/{} = {value}", section.tag.name, p.key),
                    confidence: Confidence::Low,
                    suggests: LicenseOrigin::Unknown,
                },
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_license_file;

    #[test]
    fn license_file_names() {
        for yes in [
            "LICENSE",
            "license.md",
            "Licence.txt",
            "COPYING",
            "LICENSE-MIT",
            "UNLICENSE",
        ] {
            assert!(is_license_file(yes), "{yes}");
        }
        for no in ["license_notes.gd", "LICENSES", "README.md", "mylicense", ""] {
            assert!(!is_license_file(no), "{no}");
        }
    }
}
