//! Project settings an import writes into `concordia.toml` (M21 21.25): `[input] map` naming
//! the lowered input map, and `[physics] layer_pairs` from the source's collision masks. The keys
//! are set in the file as it stands when the plan is applied (`set_keys`), keeping the rest.

use toml_edit::{DocumentMut, Item, Table};

use super::ctx::{Ctx, entry, source};
use super::input::input_map_path;
use super::{PlannedContent, PlannedFile, TomlKey};
use crate::model::IxDocument;
use crate::report::{ReportCategory, Severity};

/// The project manifest, project-relative.
pub const MANIFEST: &str = "concordia.toml";
/// The engine's physics layer count (`[physics] layer_pairs` names layers below it).
const ENGINE_LAYERS: u32 = 16;

/// The manifest keys the document sets, as one planned file (none when it sets nothing).
pub(crate) fn manifest_keys(doc: &IxDocument, ctx: &mut Ctx<'_>) -> Option<PlannedFile> {
    let mut keys = Vec::new();
    if !doc.input.is_empty() {
        let path = input_map_path(ctx);
        keys.push(key(
            ctx,
            ReportCategory::Document,
            "input",
            "map",
            path.into(),
        ));
    }
    if let Some(pairs) = layer_pairs(&doc.physics.layer_pairs, ctx) {
        keys.push(key(
            ctx,
            ReportCategory::Physics,
            "physics",
            "layer_pairs",
            pairs,
        ));
    }
    (!keys.is_empty()).then(|| PlannedFile {
        path: MANIFEST.to_owned(),
        content: PlannedContent::TomlKeys(keys),
        asset: None,
        origin: None,
    })
}

/// `[table] key = value`, reported as set.
fn key(
    ctx: &mut Ctx<'_>,
    category: ReportCategory,
    table: &str,
    key: &str,
    value: toml::Value,
) -> TomlKey {
    ctx.report(entry(
        Severity::Info,
        category,
        source("", table, key),
        &format!("manifest:{table}.{key}"),
        format!(
            "{MANIFEST} gets `[{table}] {key} = {value}`; it applies when the project next opens"
        ),
    ));
    TomlKey {
        table: table.to_owned(),
        key: key.to_owned(),
        value,
    }
}

/// The pairs as a TOML array of `[a, b]`; pairs naming a layer the engine lacks are reported
/// and left out (none: no pairs to write).
fn layer_pairs(pairs: &[[u32; 2]], ctx: &mut Ctx<'_>) -> Option<toml::Value> {
    let mut kept = Vec::new();
    for pair in pairs {
        if pair.iter().all(|l| *l < ENGINE_LAYERS) {
            let values = pair.iter().map(|l| toml::Value::Integer(i64::from(*l)));
            kept.push(toml::Value::Array(values.collect()));
            continue;
        }
        ctx.report(entry(
            Severity::Dropped,
            ReportCategory::Physics,
            source("", "physics", "layer_pairs"),
            "layer_pairs",
            format!(
                "layer pair {pair:?} names a layer past the engine's {ENGINE_LAYERS}; left out"
            ),
        ));
    }
    (!kept.is_empty()).then_some(toml::Value::Array(kept))
}

/// `text` (a TOML document) with each of `keys` set: a present key keeps its comments, a missing
/// table is appended.
pub fn set_keys(text: &str, keys: &[TomlKey]) -> Result<String, String> {
    let mut doc: DocumentMut = text.parse().map_err(|e| format!("{MANIFEST}: {e}"))?;
    for k in keys {
        let table = doc
            .entry(&k.table)
            .or_insert(Item::Table(Table::new()))
            .as_table_like_mut()
            .ok_or_else(|| format!("{MANIFEST}: `{}` is not a table", k.table))?;
        let mut value: toml_edit::Value = k
            .value
            .to_string()
            .parse()
            .map_err(|e| format!("{MANIFEST}: [{}] {}: {e}", k.table, k.key))?;
        match table.get_mut(&k.key) {
            Some(Item::Value(old)) => {
                *value.decor_mut() = old.decor().clone();
                *old = value;
            }
            _ => {
                table.insert(&k.key, Item::Value(value));
            }
        }
    }
    Ok(doc.to_string())
}
