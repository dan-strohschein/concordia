//! The private corpus: every Godot text file of the reference port must parse.

use std::path::{Path, PathBuf};

use concordia_import_godot::document::ResourceDocument;
use concordia_import_godot::import_file::ImportFile;
use concordia_import_godot::project::ProjectSettings;
use concordia_import_godot::uid::parse_uid_file;

/// Files the corpus test reads: tscn, tres, `project.godot`, `.import` and `.uid`.
fn corpus_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let entries = std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let hidden = entry.file_name().to_string_lossy().starts_with('.');
            if path.is_dir() && !hidden {
                dirs.push(path);
            } else if path.is_file() && is_corpus_file(&path) {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn is_corpus_file(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    name == "project.godot"
        || [".tscn", ".tres", ".import", ".uid"]
            .iter()
            .any(|ext| name.ends_with(ext))
}

fn parse_one(path: &Path) -> Result<(), String> {
    let src = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let result = if name == "project.godot" {
        ProjectSettings::parse(&src).and_then(|p| {
            p.input_actions()?;
            p.autoloads()?;
            p.display()?;
            p.layer_names()?;
            p.physics()?;
            p.audio().map(drop)
        })
    } else if name.ends_with(".import") {
        ImportFile::parse(&src).map(drop)
    } else if name.ends_with(".uid") {
        parse_uid_file(&src).map(drop)
    } else {
        ResourceDocument::parse(&src).map(drop)
    };
    result.map_err(|e| {
        let at = e.span.line_col(&src);
        format!("{}:{}: {e}", at.line, at.column)
    })
}

#[test]
#[ignore = "needs the private reference port: run with `just corpus` and CONCORDIA_PORT_SRC set"]
fn corpus_parses_every_tscn_tres_and_project_godot() {
    let root = std::env::var_os("CONCORDIA_PORT_SRC")
        .map(PathBuf::from)
        .expect("CONCORDIA_PORT_SRC must name the Godot project (this test fails, never skips)");
    assert!(
        root.join("project.godot").is_file(),
        "CONCORDIA_PORT_SRC has no project.godot"
    );
    let files = corpus_files(&root);
    let failures: Vec<String> = files
        .iter()
        .filter_map(|f| {
            parse_one(f)
                .err()
                .map(|e| format!("{}: {e}", f.strip_prefix(&root).unwrap_or(f).display()))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} files failed:\n{}",
        failures.len(),
        files.len(),
        failures.join("\n")
    );
    eprintln!("corpus: {} files parsed", files.len());
}
