//! The reference port's shaders (private, `CONCORDIA_PORT_PROJECT`; skipped without it): every
//! `.gdshader` translates without panicking, and the outcome counts are printed (counts only: the
//! port's names and code never leave its folder).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use concordia_import_godot::shader::translate::{Nearest, NoteKind, Outcome, translate};

fn shaders(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        let hidden = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with('.'));
        if path.is_dir() && !hidden {
            shaders(&path, out);
        } else if path.extension().is_some_and(|x| x == "gdshader") {
            out.push(path);
        }
    }
}

#[test]
fn the_port_s_shaders_translate() {
    let Some(root) = std::env::var_os("CONCORDIA_PORT_PROJECT").map(PathBuf::from) else {
        eprintln!("CONCORDIA_PORT_PROJECT unset; skipped");
        return;
    };
    let mut files = Vec::new();
    shaders(&root, &mut files);
    files.sort();
    let load = |res: &str| {
        let rel = res.strip_prefix("res://")?;
        std::fs::read_to_string(root.join(rel)).ok()
    };
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut constructs: BTreeMap<String, usize> = BTreeMap::new();
    let start = Instant::now();
    for path in &files {
        let code = std::fs::read_to_string(path).unwrap_or_default();
        let rel = path.strip_prefix(&root).unwrap_or(path).to_string_lossy();
        let t = translate(&code, &format!("res://{rel}"), &load, &Nearest::default());
        let kind = match &t.outcome {
            Outcome::Untranslated(u) => {
                if std::env::var_os("CONCORDIA_PORT_VERBOSE").is_some() {
                    eprintln!("{rel}:{}: {} ({})", u.at.line, u.message, u.feature);
                }
                *constructs.entry(u.feature.clone()).or_default() += 1;
                "untranslated"
            }
            Outcome::Plain => "plain",
            Outcome::Slang(_) if t.notes.iter().any(|n| n.kind == NoteKind::NeedsAgent) => {
                "slang with NeedsAgent hints"
            }
            Outcome::Slang(_) if !t.notes.is_empty() => "slang, approximated",
            Outcome::Slang(_) => "slang, complete",
        };
        *counts.entry(kind).or_default() += 1;
    }
    eprintln!(
        "{} shaders in {:?}: {counts:?}; untranslated by construct: {constructs:?}",
        files.len(),
        start.elapsed()
    );
}
