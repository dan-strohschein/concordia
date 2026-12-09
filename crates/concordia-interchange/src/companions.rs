//! Files a copied asset reads beside it (a `.gltf`'s external buffers and images,
//! [`concordia_assets::Importer::companions`]): planned as copies at the same relative place
//! beside the asset's copy, so staging and the committed asset both find them.

use std::path::{Component, Path};

use concordia_assets::companion_path;

use crate::error::IxError;
use crate::lower::{ImportPlan, PlannedContent, PlannedFile};
use crate::report::{ReportCategory, ReportEntry, Severity, SourceRef};

/// Names the files a source reads beside it, from its source-relative path and bytes.
pub type CompanionNames<'a> = &'a dyn Fn(&Path, &[u8]) -> Vec<String>;

impl ImportPlan {
    /// Plans each copied asset's companions (from `source_root`) as copies beside it. Ones
    /// already planned or missing from the source are skipped (the asset's import names a
    /// missing one it needs); one outside the source folder is a `Blocked` entry.
    pub fn add_companions(
        &mut self,
        source_root: &Path,
        companions: CompanionNames<'_>,
    ) -> Result<(), IxError> {
        let mut added = Vec::new();
        let mut blocked = Vec::new();
        for file in self.files.iter().filter(|f| f.asset.is_some()) {
            let PlannedContent::Copy(from) = &file.content else {
                continue;
            };
            let Ok(source) = from.strip_prefix(source_root) else {
                continue;
            };
            // Applying reads the asset again and reports a file it can't read.
            let Ok(bytes) = std::fs::read(from) else {
                continue;
            };
            for name in companions(source, &bytes) {
                match companion_copy(source_root, source, file, &name) {
                    Ok(copy) => added.push(copy),
                    Err(entry) => blocked.push(*entry),
                }
            }
        }
        added.retain(|c| !self.files.iter().any(|f| f.path == c.path) && copy_exists(c));
        added.sort_by(|a, b| a.path.cmp(&b.path));
        added.dedup_by(|a, b| a.path == b.path);
        self.summary.assets += added.len() as u32;
        self.files.extend(added);
        self.files.sort_by(|a, b| a.path.cmp(&b.path));
        self.summary.files = self.files.len() as u32;
        self.add_report_entries(blocked)
    }
}

/// The copy of companion `name` of `asset` (read from `source`), or why it can't be copied.
fn companion_copy(
    source_root: &Path,
    source: &Path,
    asset: &PlannedFile,
    name: &str,
) -> Result<PlannedFile, Box<ReportEntry>> {
    let refuse = |e: concordia_assets::AssetError| {
        Box::new(ReportEntry::new(
            Severity::Blocked,
            ReportCategory::Asset,
            SourceRef {
                file: slash_path(source),
                object: String::new(),
                property_path: name.to_owned(),
            },
            "companion",
            format!("{e}; only files inside the source folder are copied with it"),
        ))
    };
    let from = companion_path(source, name).map_err(refuse)?;
    let to = companion_path(Path::new(&asset.path), name).map_err(refuse)?;
    Ok(PlannedFile {
        path: slash_path(&to),
        content: PlannedContent::Copy(source_root.join(&from)),
        asset: None,
        origin: Some(slash_path(&from)),
    })
}

/// Whether a planned copy's source exists.
fn copy_exists(file: &PlannedFile) -> bool {
    matches!(&file.content, PlannedContent::Copy(from) if from.is_file())
}

/// A relative path with `/` separators.
fn slash_path(path: &Path) -> String {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(part) => Some(part.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lower::{PlanSummary, PlannedAsset};

    const DEST: &str = "imported/x";

    /// A source folder with `files`, and a plan copying `assets` from it.
    fn plan(files: &[&str], assets: &[&str]) -> (tempfile::TempDir, ImportPlan) {
        let dir = tempfile::tempdir().unwrap();
        for f in files {
            let path = dir.path().join(f);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, f.as_bytes()).unwrap();
        }
        let files = assets
            .iter()
            .map(|a| PlannedFile {
                path: format!("{DEST}/assets/{a}"),
                content: PlannedContent::Copy(dir.path().join(a)),
                asset: Some(PlannedAsset {
                    id: concordia_core::id::name_based(concordia_core::id::Uuid::nil(), b"t")
                        .unwrap(),
                    settings: None,
                }),
                origin: None,
            })
            .collect();
        let plan = ImportPlan {
            dest: DEST.into(),
            files,
            report: Default::default(),
            provenance: Default::default(),
            coverage: Vec::new(),
            summary: PlanSummary::default(),
            inventory: Vec::new(),
        };
        (dir, plan)
    }

    /// Every `.gltf` names `x.bin`, `../tex/t.png` and `missing.bin`; other files name nothing.
    fn names(path: &Path, _bytes: &[u8]) -> Vec<String> {
        match path.extension().and_then(|e| e.to_str()) {
            Some("gltf") => vec!["x.bin".into(), "../tex/t.png".into(), "missing.bin".into()],
            _ => Vec::new(),
        }
    }

    fn paths(plan: &ImportPlan) -> Vec<&str> {
        plan.files.iter().map(|f| f.path.as_str()).collect()
    }

    #[test]
    fn companions_are_planned_as_copies_beside_their_asset() {
        let (dir, mut plan) = plan(
            &["m/a.gltf", "m/b.gltf", "m/x.bin", "tex/t.png"],
            &["m/a.gltf", "m/b.gltf"],
        );
        plan.add_companions(dir.path(), &names).unwrap();
        assert_eq!(
            paths(&plan),
            [
                "imported/x/assets/m/a.gltf",
                "imported/x/assets/m/b.gltf",
                "imported/x/assets/m/x.bin",
                "imported/x/assets/tex/t.png",
            ],
            "each once, a missing one skipped"
        );
        let bin = &plan.files[2];
        assert_eq!(
            bin.content,
            PlannedContent::Copy(dir.path().join("m/x.bin"))
        );
        assert!(bin.asset.is_none(), "a companion is a plain copy");
        assert_eq!(plan.summary.assets, 2);
        assert_eq!(plan.summary.files, 4);
        assert!(plan.report.entries.is_empty());
    }

    #[test]
    fn a_companion_already_planned_keeps_its_plan() {
        let (dir, mut plan) = plan(
            &["m/a.gltf", "m/x.bin", "tex/t.png"],
            &["m/a.gltf", "tex/t.png"],
        );
        plan.add_companions(dir.path(), &names).unwrap();
        let texture = plan
            .files
            .iter()
            .find(|f| f.path.ends_with("tex/t.png"))
            .unwrap();
        assert!(texture.asset.is_some(), "the texture stays an asset");
        assert_eq!(plan.files.len(), 3);
    }

    #[test]
    fn a_companion_outside_the_source_is_blocked_and_reported() {
        let (dir, mut plan) = plan(&["a.gltf", "x.bin"], &["a.gltf"]);
        plan.add_companions(dir.path(), &names).unwrap();
        assert_eq!(
            paths(&plan),
            [
                "imported/x/assets/a.gltf",
                "imported/x/assets/x.bin",
                "imported/x/import-report.ron"
            ]
        );
        let [entry] = plan.report.entries.as_slice() else {
            panic!("{:?}", plan.report.entries)
        };
        assert_eq!(entry.severity, Severity::Blocked);
        assert_eq!(entry.category, ReportCategory::Asset);
        assert_eq!(entry.source_ref.file, "a.gltf");
        assert!(entry.message.contains("../tex/t.png"), "{}", entry.message);
        assert_eq!(plan.report.summary.blocked, 1);
        let PlannedContent::Text(report) = &plan.files[2].content else {
            panic!("the report is text")
        };
        assert!(report.contains("Blocked"), "{report}");
    }

    #[test]
    fn assets_that_are_not_source_copies_are_left_alone() {
        let (dir, mut plan) = plan(&["m/x.bin"], &[]);
        plan.files.push(PlannedFile {
            path: format!("{DEST}/assets/m/gen.gltf"),
            content: PlannedContent::Bytes(b"{}".to_vec()),
            asset: None,
            origin: None,
        });
        plan.files.push(PlannedFile {
            path: format!("{DEST}/assets/m/elsewhere.gltf"),
            content: PlannedContent::Copy("/nowhere/elsewhere.gltf".into()),
            asset: Some(PlannedAsset {
                id: concordia_core::id::name_based(concordia_core::id::Uuid::nil(), b"t").unwrap(),
                settings: None,
            }),
            origin: None,
        });
        plan.add_companions(dir.path(), &names).unwrap();
        assert_eq!(plan.files.len(), 2, "{:?}", paths(&plan));
    }
}
