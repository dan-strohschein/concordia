//! Data resources (D7): a `.tres` whose script has a `class_name` → an interchange data
//! document with its type and every field, nested sub-resources included. Every `.tres` such a
//! document links to (an `ExtResource` field), directly or through other links, becomes one too,
//! typed by its script class or Godot type (M21 21.36), so a script following the link reads it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use base64::Engine as _;
use concordia_interchange::{
    IxDataDoc, IxDataValue, IxDocument, ReportCategory, ReportEntry, Severity, SourceRef,
};

use super::res::Res;
use super::theme::stem;
use crate::map::project_mapper::{ProjectMapper, ProjectView};
use crate::map::value::file_id;
use crate::res_path::ResPath;
use crate::text::{Format, GodotVariant, emit_variant};

/// How deep nested resources may go (Godot files can't cycle, but a bad one could).
const MAX_DEPTH: usize = 32;

/// Maps every script-class resource in the project.
pub(crate) struct DataResources;

impl ProjectMapper for DataResources {
    fn name(&self) -> &'static str {
        "data_resources"
    }

    fn map(&self, project: &ProjectView<'_>, doc: &mut IxDocument) {
        let resources = project.ctx.resources;
        let mut queue: VecDeque<&ResPath> = resources
            .iter()
            .filter(|(_, file)| file.header.script_class.is_some())
            .map(|(path, _)| path)
            .collect();
        let mut seen: BTreeSet<&ResPath> = queue.iter().copied().collect();
        while let Some(path) = queue.pop_front() {
            let Some(res) = Res::of_file(project.ctx, path) else {
                continue;
            };
            let mut reader = Reader {
                root: project.root,
                file: path,
                entries: Vec::new(),
                links: Vec::new(),
            };
            let fields = reader.fields(&res, 0);
            doc.data.push(IxDataDoc {
                id: file_id(path),
                name: stem(path),
                type_name: resources
                    .get(path)
                    .and_then(|f| f.header.script_class.clone())
                    .unwrap_or_else(|| reader.class_of(&res)),
                fields,
            });
            doc.report.entries.append(&mut reader.entries);
            for link in reader.links {
                if let Some((linked, _)) = resources.get_key_value(&link)
                    && seen.insert(linked)
                {
                    queue.push_back(linked);
                }
            }
        }
    }
}

/// Converts one data file's values, collecting what doesn't carry.
struct Reader<'r> {
    root: &'r Path,
    file: &'r ResPath,
    entries: Vec<ReportEntry>,
    /// The resource files its fields link to.
    links: Vec<ResPath>,
}

impl Reader<'_> {
    /// A resource's properties, its script aside (the script is the type).
    fn fields(&mut self, res: &Res<'_>, depth: usize) -> BTreeMap<String, IxDataValue> {
        res.properties
            .iter()
            .filter(|p| p.key != "script")
            .map(|p| (p.key.clone(), self.value(res, &p.key, &p.value, depth)))
            .collect()
    }

    fn value(&mut self, res: &Res<'_>, key: &str, v: &GodotVariant, depth: usize) -> IxDataValue {
        use GodotVariant as G;
        use IxDataValue as D;
        let floats = |xs: &[f64]| D::List(xs.iter().map(|x| D::Float(*x)).collect());
        let ints = |xs: &[i64]| D::List(xs.iter().map(|x| D::Int(*x)).collect());
        match v {
            G::Nil => D::Nil,
            G::Bool(b) => D::Bool(*b),
            G::Int(i) => D::Int(*i),
            G::Float(f) if f.is_finite() => D::Float(*f),
            G::String(s) | G::StringName(s) | G::NodePath(s) => D::Text(s.clone()),
            G::Vector2(x) => floats(x),
            G::Vector3(x) => floats(x),
            G::Vector4(x) | G::Color(x) | G::Quaternion(x) | G::Rect2(x) | G::Plane(x) => floats(x),
            G::Aabb(x) => floats(x),
            G::Vector2i(x) => ints(&x.map(i64::from)),
            G::Vector3i(x) => ints(&x.map(i64::from)),
            G::Vector4i(x) | G::Rect2i(x) => ints(&x.map(i64::from)),
            G::PackedByteArray(b) => D::Bytes(base64::engine::general_purpose::STANDARD.encode(b)),
            G::PackedInt32Array(x) => ints(&x.iter().map(|i| i64::from(*i)).collect::<Vec<_>>()),
            G::PackedInt64Array(x) => ints(x),
            G::PackedFloat32Array(x) => {
                floats(&x.iter().map(|f| f64::from(*f)).collect::<Vec<_>>())
            }
            G::PackedFloat64Array(x) => floats(x),
            G::PackedStringArray(x) => D::List(x.iter().map(|s| D::Text(s.clone())).collect()),
            G::PackedVector2Array(x) => D::List(x.iter().map(|v| floats(v)).collect()),
            G::PackedVector3Array(x) => D::List(x.iter().map(|v| floats(v)).collect()),
            G::PackedVector4Array(x) | G::PackedColorArray(x) => {
                D::List(x.iter().map(|v| floats(v)).collect())
            }
            G::Array(items) | G::TypedArray { items, .. } => D::List(
                items
                    .iter()
                    .map(|i| self.value(res, key, i, depth + 1))
                    .collect(),
            ),
            G::Dictionary(entries) | G::TypedDictionary { entries, .. } => D::Map(
                entries
                    .iter()
                    .map(|(k, v)| (dict_key(k), self.value(res, key, v, depth + 1)))
                    .collect(),
            ),
            G::Resource(r) => self.resource(res, key, r, depth),
            other => self.unsupported(key, other),
        }
    }

    /// A nested sub-resource as an object, a file reference as its path.
    fn resource(
        &mut self,
        res: &Res<'_>,
        key: &str,
        r: &crate::text::ResourceRef,
        depth: usize,
    ) -> IxDataValue {
        if let Some(path) = res.external_path(&GodotVariant::Resource(r.clone())) {
            let file = IxDataValue::File(path.relative().to_owned());
            self.links.push(path);
            return file;
        }
        let Some(sub) = res.follow(r).filter(|_| depth < MAX_DEPTH) else {
            return self.unsupported(key, &GodotVariant::Resource(r.clone()));
        };
        IxDataValue::Object {
            type_name: self.class_of(&sub),
            fields: self.fields(&sub, depth + 1),
        }
    }

    /// The script class of a resource, else its Godot type.
    fn class_of(&self, sub: &Res<'_>) -> String {
        sub.get("script")
            .and_then(|s| sub.external_path(s))
            .and_then(|p| std::fs::read_to_string(p.to_fs(self.root)).ok())
            .and_then(|src| class_name(&src))
            .unwrap_or_else(|| sub.type_name.to_owned())
    }

    fn unsupported(&mut self, key: &str, v: &GodotVariant) -> IxDataValue {
        let text = emit_variant(v, Format::V4);
        self.entries.push(ReportEntry::new(
            Severity::Approximated,
            ReportCategory::Data,
            SourceRef {
                file: file_id(self.file).to_string(),
                object: String::new(),
                property_path: key.to_owned(),
            },
            key,
            format!("{text} has no data value; it is kept as its Godot text"),
        ));
        IxDataValue::Text(text)
    }
}

/// A dictionary key as text.
fn dict_key(k: &GodotVariant) -> String {
    k.as_str()
        .map_or_else(|| emit_variant(k, Format::V4), str::to_owned)
}

/// The `class_name` a GDScript declares.
fn class_name(src: &str) -> Option<String> {
    src.lines().find_map(|l| {
        let rest = l.trim().strip_prefix("class_name")?;
        let name = rest.split_whitespace().next()?;
        (!name.is_empty()).then(|| name.to_owned())
    })
}
