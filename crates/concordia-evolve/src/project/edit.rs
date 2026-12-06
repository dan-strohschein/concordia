//! `concordia.toml [plugins]` edits through `toml_edit`, so the author's comments, spacing and
//! key order survive; only the edited entry changes.

use toml_edit::{DocumentMut, InlineTable, Item, Table, Value};

use super::ProjectError;
use crate::{PluginEntry, PluginId, PluginSource, PluginsSection};

const PLUGINS: &str = "plugins";

/// The `[plugins]` table of a `concordia.toml` text (empty when absent).
pub fn plugins_section(text: &str) -> Result<PluginsSection, ProjectError> {
    let table: toml::Table = toml::from_str(text).map_err(invalid)?;
    match table.get(PLUGINS) {
        None => Ok(PluginsSection::new()),
        Some(value) => value
            .clone()
            .try_into()
            .map_err(|e| ProjectError::ConcordiaToml {
                message: format!("[plugins]: {e}"),
            }),
    }
}

/// `text` with `[plugins]` `id` set to `entry`: replaced in place (keeping its comment) or
/// appended, creating `[plugins]` at the end when missing.
pub fn with_plugin(text: &str, id: &PluginId, entry: &PluginEntry) -> Result<String, ProjectError> {
    let mut doc = parse(text)?;
    if doc.get(PLUGINS).is_none() {
        append_table(&mut doc, PLUGINS);
    }
    let table = plugins_mut(&mut doc)?;
    let mut value = Value::InlineTable(inline(entry));
    match table.get_mut(id.as_str()) {
        Some(Item::Value(old)) => {
            *value.decor_mut() = old.decor().clone();
            *old = value;
        }
        _ => {
            table.insert(id.as_str(), Item::Value(value));
        }
    }
    Ok(doc.to_string())
}

/// `text` without `[plugins]` `id`; an emptied `[plugins]` goes too, leaving any comment above
/// it where it was.
pub fn without_plugin(text: &str, id: &PluginId) -> Result<String, ProjectError> {
    let mut doc = parse(text)?;
    let table = plugins_mut(&mut doc).map_err(|_| not_listed(id))?;
    table.remove(id.as_str()).ok_or_else(|| not_listed(id))?;
    if table.is_empty() {
        remove_table(&mut doc, PLUGINS);
    }
    Ok(doc.to_string())
}

fn parse(text: &str) -> Result<DocumentMut, ProjectError> {
    text.parse().map_err(invalid)
}

fn invalid(error: impl std::fmt::Display) -> ProjectError {
    ProjectError::ConcordiaToml {
        message: error.to_string(),
    }
}

fn not_listed(id: &PluginId) -> ProjectError {
    ProjectError::NotInProject {
        id: id.clone(),
        suggestion: None,
    }
}

fn plugins_mut(doc: &mut DocumentMut) -> Result<&mut dyn toml_edit::TableLike, ProjectError> {
    doc.get_mut(PLUGINS)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| ProjectError::ConcordiaToml {
            message: "`plugins` must be a table ([plugins])".into(),
        })
}

/// One entry as an inline table: `{ path = … }` or `{ git = …, rev = … }`, then `enabled` (only
/// when false) and `license_override`.
fn inline(entry: &PluginEntry) -> InlineTable {
    let mut table = InlineTable::new();
    match &entry.source {
        PluginSource::Path(path) => {
            table.insert("path", path.as_str().into());
        }
        PluginSource::Git { url, rev } => {
            table.insert("git", url.as_str().into());
            table.insert("rev", rev.as_str().into());
        }
    }
    if !entry.enabled {
        table.insert("enabled", false.into());
    }
    if let Some(reason) = &entry.license_override {
        table.insert("license_override", reason.as_str().into());
    }
    table.fmt();
    table
}

/// Appends an empty `[name]` after everything, moving the document's trailing comments above it.
fn append_table(doc: &mut DocumentMut, name: &str) {
    let trailing = doc.trailing().as_str().unwrap_or_default().to_owned();
    doc.set_trailing("");
    let mut table = Table::new();
    table.decor_mut().set_prefix(format!("{trailing}\n"));
    doc.insert(name, Item::Table(table));
}

/// Removes `[name]`, handing the comments above it (less one blank separator line) to the next
/// table, or to the document's end.
fn remove_table(doc: &mut DocumentMut, name: &str) {
    let Some(Item::Table(table)) = doc.remove(name) else {
        return;
    };
    let prefix = table
        .decor()
        .prefix()
        .and_then(|p| p.as_str())
        .unwrap_or_default();
    let kept = if prefix == "\n" || prefix.ends_with("\n\n") {
        &prefix[..prefix.len() - 1]
    } else {
        prefix
    };
    if kept.is_empty() {
        return;
    }
    match next_table(doc.as_table_mut(), table.position()) {
        Some(next) => {
            let old = next
                .decor()
                .prefix()
                .and_then(|p| p.as_str())
                .unwrap_or_default();
            let joined = format!("{kept}{old}");
            next.decor_mut().set_prefix(joined);
        }
        None => {
            let old = doc.trailing().as_str().unwrap_or_default();
            let joined = format!("{kept}{old}");
            doc.set_trailing(joined);
        }
    }
}

/// The table written first after `position`, at any depth.
fn next_table(root: &mut Table, position: Option<isize>) -> Option<&mut Table> {
    let after = position?;
    let mut best: Option<(isize, Vec<Step>)> = None;
    find_after(root, after, &mut Vec::new(), &mut best);
    let (_, path) = best?;
    path.iter().try_fold(root, |table, step| match step {
        Step::Key(key) => table.get_mut(key)?.as_table_mut(),
        Step::Array(key, i) => table.get_mut(key)?.as_array_of_tables_mut()?.get_mut(*i),
    })
}

/// One step from a table to a child table.
#[derive(Clone)]
enum Step {
    Key(String),
    Array(String, usize),
}

/// Records in `best` the path to the table with the smallest position above `after`.
fn find_after(
    table: &Table,
    after: isize,
    path: &mut Vec<Step>,
    best: &mut Option<(isize, Vec<Step>)>,
) {
    let mut consider = |child: &Table, step: Step, path: &mut Vec<Step>| {
        path.push(step);
        if let Some(pos) = child.position().filter(|p| *p > after)
            && best.as_ref().is_none_or(|(b, _)| pos < *b)
        {
            *best = Some((pos, path.clone()));
        }
        find_after(child, after, path, best);
        path.pop();
    };
    for (key, item) in table.iter() {
        match item {
            Item::Table(child) => consider(child, Step::Key(key.to_owned()), path),
            Item::ArrayOfTables(array) => {
                for (i, child) in array.iter().enumerate() {
                    consider(child, Step::Array(key.to_owned(), i), path);
                }
            }
            _ => {}
        }
    }
}
