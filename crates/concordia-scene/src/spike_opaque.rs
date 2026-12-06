//! Spike S2 (M6 6.0b, throwaway): read every component as an opaque value and write it back.
//!
//! Method 1 re-emits the parsed syntax node with a generic canonical printer (no registry).
//! Method 2 slices the component value's source text by its byte span and emits it verbatim.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;

use crate::error::SceneError;
use crate::model::FORMAT_VERSION;
use crate::read::{Fields, parse_error, syntax};
use crate::syntax::{Body, Kind, Node, parse};
use crate::write::{header, quote};

const INDENT: &str = "    ";

/// How an opaque component value is kept and written back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpikeMethod {
    /// Method 1: the syntax node, re-emitted by a generic printer in canonical style.
    Reemit,
    /// Method 2: the value's source text, emitted verbatim.
    Slice,
}

/// Reads a scene or prefab with every component opaque and writes it in canonical layout.
pub fn spike_roundtrip(text: &str, method: SpikeMethod) -> Result<String, SceneError> {
    let root = parse(text).map_err(syntax)?;
    let kind = match &root.kind {
        Kind::Call {
            name: Some(name), ..
        } if name == "Scene" || name == "Prefab" => name.clone(),
        _ => return Err(parse_error(root.pos, "expected Scene(...) or Prefab(...)")),
    };
    let prefab = kind == "Prefab";
    let allowed: &[&str] = if prefab {
        &["format", "id", "name", "root", "entities"]
    } else {
        &["format", "id", "name", "entities"]
    };
    let fields = Fields::of(&root, &kind, allowed)?;
    fields.format()?;
    let mut out = header(&kind.to_lowercase());
    out.push_str(&format!("{kind}(\n    format: {FORMAT_VERSION},\n"));
    out.push_str(&format!("    id: {},\n", quote(&fields.string("id")?)));
    out.push_str(&format!("    name: {},\n", quote(&fields.string("name")?)));
    if prefab {
        out.push_str(&format!("    root: {},\n", quote(&fields.string("root")?)));
    }
    write_entities(&mut out, fields.get("entities")?, text, method)?;
    out.push_str(")\n");
    Ok(out)
}

/// One entity: its id and opaque components (name to rendered text), sorted by name.
type OpaqueEntity = (EntityId, BTreeMap<String, String>);

fn write_entities(
    out: &mut String,
    node: &Node,
    text: &str,
    method: SpikeMethod,
) -> Result<(), SceneError> {
    let Kind::List(items) = &node.kind else {
        return Err(parse_error(node.pos, "`entities` must be a list"));
    };
    let mut entities = items
        .iter()
        .map(|item| entity(item, text, method))
        .collect::<Result<Vec<OpaqueEntity>, _>>()?;
    if entities.is_empty() {
        out.push_str("    entities: [],\n");
        return Ok(());
    }
    entities.sort_by_key(|e| e.0);
    out.push_str("    entities: [\n");
    for (id, components) in entities {
        out.push_str(&format!(
            "        Entity(\n            id: {},\n",
            quote(&id.to_string())
        ));
        if components.is_empty() {
            out.push_str("            components: {},\n");
        } else {
            out.push_str("            components: {\n");
            for (name, value) in components {
                out.push_str(&format!("                {}: {value},\n", quote(&name)));
            }
            out.push_str("            },\n");
        }
        out.push_str("        ),\n");
    }
    out.push_str("    ],\n");
    Ok(())
}

fn entity(item: &Node, text: &str, method: SpikeMethod) -> Result<OpaqueEntity, SceneError> {
    let fields = Fields::of(item, "Entity", &["id", "components"])?;
    let id_text = fields.string("id")?;
    let id: EntityId = id_text
        .parse()
        .map_err(|e| parse_error(item.pos, &format!("invalid `id`: {e}")))?;
    let node = fields.get("components")?;
    let Kind::Map(entries) = &node.kind else {
        return Err(parse_error(node.pos, "`components` must be a map"));
    };
    let mut components = BTreeMap::new();
    for (key, value) in entries {
        let Kind::Str(name) = &key.kind else {
            return Err(parse_error(key.pos, "component names must be strings"));
        };
        let rendered = match method {
            SpikeMethod::Reemit => print(value, 4),
            SpikeMethod::Slice => text[value.pos.offset..value.end].to_owned(),
        };
        components.insert(name.clone(), rendered);
    }
    Ok((id, components))
}

fn pad(indent: usize) -> String {
    INDENT.repeat(indent)
}

/// Method 1's generic printer: canonical layout from the syntax alone, source field order kept.
fn print(node: &Node, indent: usize) -> String {
    match &node.kind {
        Kind::Str(s) => quote(s),
        Kind::Num(n) | Kind::Ident(n) => n.clone(),
        Kind::Call { name, body } => call(name.as_deref().unwrap_or(""), body, indent),
        Kind::List(items) => block('[', ']', items.iter().map(|i| print(i, indent + 1)), indent),
        Kind::Map(entries) => block(
            '{',
            '}',
            entries
                .iter()
                .map(|(k, v)| format!("{}: {}", print(k, indent + 1), print(v, indent + 1))),
            indent,
        ),
    }
}

fn call(prefix: &str, body: &Body, indent: usize) -> String {
    match body {
        Body::Fields(fields) if fields.is_empty() => format!("{prefix}()"),
        Body::Fields(fields) => {
            let inner = pad(indent + 1);
            let lines: String = fields
                .iter()
                .map(|f| format!("{inner}{}: {},\n", f.name, print(&f.value, indent + 1)))
                .collect();
            format!("{prefix}(\n{lines}{})", pad(indent))
        }
        // `Some(x)` and newtype variants wrap their payload at the same indent.
        Body::Items(items) if items.len() == 1 && !prefix.is_empty() => {
            format!("{prefix}({})", print(&items[0], indent))
        }
        Body::Items(items) => {
            let rendered: Vec<String> = items.iter().map(|i| print(i, indent + 1)).collect();
            if rendered.iter().all(|r| !r.contains('\n')) {
                return format!("{prefix}({})", rendered.join(", "));
            }
            let inner = pad(indent + 1);
            let body: String = rendered.iter().map(|r| format!("{inner}{r},\n")).collect();
            format!("{prefix}(\n{body}{})", pad(indent))
        }
    }
}

fn block(open: char, close: char, items: impl Iterator<Item = String>, indent: usize) -> String {
    let inner = pad(indent + 1);
    let body: String = items.map(|r| format!("{inner}{r},\n")).collect();
    if body.is_empty() {
        return format!("{open}{close}");
    }
    format!("{open}\n{body}{}{close}", pad(indent))
}
