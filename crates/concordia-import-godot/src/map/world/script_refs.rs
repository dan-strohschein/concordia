//! `res://` string literals in GDScript source (M21 21.36, 21.42): the files and folders a game
//! names, and which folders it lists or builds paths in at run time (`DirAccess.open(DIR)`,
//! `DIR + name + ".png"`, `"res://ui/%s.png" % name`), so their files can be imported.

use std::path::Path;

use crate::res_path::ResPath;

/// One `res://` literal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResLiteral {
    /// The project-relative path (no slash at the end; a format string is cut to its folder).
    pub path: String,
    /// Whether the script lists the folder or builds paths in it at run time.
    pub dynamic: bool,
}

/// Every script in `files` with the `res://` literals it holds.
pub(crate) fn project_literals(root: &Path, files: &[ResPath]) -> Vec<(ResPath, Vec<ResLiteral>)> {
    files
        .iter()
        .filter(|f| f.relative().ends_with(".gd"))
        .filter_map(|f| {
            Some((
                f.clone(),
                literals(&std::fs::read_to_string(f.to_fs(root)).ok()?),
            ))
        })
        .collect()
}

/// The `res://` string literals in GDScript source (the root alone is left out).
pub(crate) fn literals(src: &str) -> Vec<ResLiteral> {
    let lines: Vec<&str> = src.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        for quote in ['"', '\''] {
            let open = format!("{quote}res://");
            let mut rest = *line;
            while let Some(at) = rest.find(&open) {
                let tail = &rest[at + open.len()..];
                let end = tail.find(quote).unwrap_or(tail.len());
                let after = tail.get(end + 1..).unwrap_or("");
                if let Some(lit) = literal(&tail[..end], line, after, &lines, i) {
                    out.push(lit);
                }
                rest = &tail[end.min(tail.len())..];
                rest = rest.get(1..).unwrap_or("");
            }
        }
    }
    out
}

/// The literal `text` (after `res://`) on `line`, followed by `after`.
fn literal(text: &str, line: &str, after: &str, lines: &[&str], at: usize) -> Option<ResLiteral> {
    let placeholder = text.find(['%', '{']);
    let path = match placeholder {
        Some(p) => text[..p].rsplit_once('/').map_or("", |(dir, _)| dir),
        None => text,
    };
    let path = path.trim_end_matches('/');
    if path.is_empty() || path.split('/').any(|p| p == "..") {
        return None;
    }
    let dynamic = placeholder.is_some()
        || text.ends_with('/')
        || after.trim_start().starts_with(['+', '%'])
        || lists_folder(line)
        || assigned_name(line).is_some_and(|name| name_used_as_folder(name, lines, at));
    Some(ResLiteral {
        path: path.to_owned(),
        dynamic,
    })
}

/// Whether `line` lists a folder (`DirAccess`, `ResourceLoader.list_directory`).
fn lists_folder(line: &str) -> bool {
    line.contains("DirAccess") || line.contains("list_directory")
}

/// The constant or variable a line assigns (`const ICONS := "res://…"`).
fn assigned_name(line: &str) -> Option<&str> {
    let rest = line.trim_start();
    let rest = rest
        .strip_prefix("const ")
        .or_else(|| rest.strip_prefix("var "))
        .or_else(|| rest.strip_prefix("static var "))?;
    let name = rest
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .next()?;
    (!name.is_empty()).then_some(name)
}

/// Whether `name` (assigned on line `at`) is listed or has paths built from it elsewhere.
fn name_used_as_folder(name: &str, lines: &[&str], at: usize) -> bool {
    lines.iter().enumerate().any(|(i, line)| {
        i != at
            && word_positions(line, name).any(|p| {
                let after = line[p + name.len()..].trim_start();
                lists_folder(line) || after.starts_with('+') || after.starts_with('%')
            })
    })
}

/// Where `name` stands as a whole word in `line`.
fn word_positions<'l>(line: &'l str, name: &'l str) -> impl Iterator<Item = usize> + 'l {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    line.match_indices(name).map(|(p, _)| p).filter(move |&p| {
        let before = line[..p].chars().next_back().is_none_or(|c| !word(c));
        let after = line[p + name.len()..]
            .chars()
            .next()
            .is_none_or(|c| !word(c));
        before && after
    })
}

/// Whether project-relative `named` is `rel` or a folder holding it.
pub(crate) fn names(named: &str, rel: &str) -> bool {
    !named.is_empty()
        && (named == rel
            || rel
                .strip_prefix(named)
                .is_some_and(|rest| rest.starts_with('/')))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(src: &str) -> Vec<(String, bool)> {
        literals(src)
            .into_iter()
            .map(|l| (l.path, l.dynamic))
            .collect()
    }

    #[test]
    fn literals_name_files_and_folders_but_not_the_root() {
        let src =
            "const A := \"res://story/quests\"\nvar b = 'res://x/y.qst'\nvar c = \"res://\"\n";
        assert_eq!(
            paths(src),
            [("story/quests".into(), false), ("x/y.qst".into(), false)]
        );
        assert!(names("story/quests", "story/quests/a.qst"));
        assert!(!names("story/quest", "story/quests/a.qst"));
        assert!(names("x/y.qst", "x/y.qst"));
    }

    #[test]
    fn folders_built_on_or_listed_at_run_time_are_dynamic() {
        let src = "const ICONS := \"res://ui/icons\"\n\
                   func a(n):\n\
                   \tvar t = load(ICONS + \"/\" + n + \".png\")\n\
                   \tvar u = load(\"res://ui/frames/\" + n)\n\
                   \tvar v = load(\"res://ui/art/%s.png\" % n)\n\
                   \tvar d = DirAccess.open(\"res://ui/maps\")\n\
                   \tvar f = load(\"res://ui/fixed.png\")\n";
        assert_eq!(
            paths(src),
            [
                ("ui/icons".into(), true),
                ("ui/frames".into(), true),
                ("ui/art".into(), true),
                ("ui/maps".into(), true),
                ("ui/fixed.png".into(), false),
            ]
        );
    }
}
