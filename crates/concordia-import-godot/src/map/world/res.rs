//! Resources a node uses (sub-resources and `.tres` files), read like a node's properties:
//! typed values with Godot's defaults, references followed, and what no mapper reads kept.

use std::collections::BTreeSet;

use concordia_interchange::{IxComponent, IxId, ReportCategory, Severity};

use crate::map::value::{number, raw_json};
use crate::map::view::{MapContext, MappedNode, NodeView, Resolved, ResourceView};
use crate::res_path::ResPath;
use crate::text::{GodotVariant, Property, ResourceRef};

/// One resource's properties in the file that declares it, with the context to follow its
/// references.
#[derive(Clone, Copy)]
pub(crate) struct Res<'a> {
    view: ResourceView<'a>,
    /// The file declaring it.
    pub file: &'a ResPath,
    /// Its Godot class.
    pub type_name: &'a str,
    /// Its properties, in source order.
    pub properties: &'a [Property],
    ctx: &'a MapContext<'a>,
}

impl<'a> Res<'a> {
    /// The resource node property `key` names (a sub-resource or a `.tres` file).
    pub fn of_node(node: &NodeView<'a>, key: &str) -> Option<Self> {
        Self::from_resolved(&node.resource(key)?, node.ctx)
    }

    /// The main `[resource]` of the `.tres` file at `path`.
    pub fn of_file(ctx: &'a MapContext<'a>, path: &ResPath) -> Option<Self> {
        let resolved = Resolved::External {
            path: path.clone(),
            type_name: "",
        };
        Self::from_resolved(&resolved, ctx)
    }

    /// The resource `resolved` names, if it loads.
    pub fn from_resolved(resolved: &Resolved<'a>, ctx: &'a MapContext<'a>) -> Option<Self> {
        let view = ctx.load(resolved)?;
        Some(Self {
            view,
            file: view.file,
            type_name: view.type_name,
            properties: view.properties,
            ctx,
        })
    }

    /// Its interchange id (`godot:res://file` or `godot:res://file::sub_id`).
    pub fn id(&self) -> IxId {
        self.view.id()
    }

    /// The value of `key` (the last of duplicate keys, as Godot reads them).
    pub fn get(&self, key: &str) -> Option<&'a GodotVariant> {
        self.view.get(key)
    }

    /// What the resource property `key` names (a model's sub-resource stays a reference).
    pub fn resolved(&self, key: &str) -> Option<Resolved<'a>> {
        self.view.resource(key, self.ctx)
    }

    /// The context this resource's references resolve in.
    pub fn ctx(&self) -> &'a MapContext<'a> {
        self.ctx
    }

    /// The resource property `key` names, in this resource's file.
    pub fn sub(&self, key: &str) -> Option<Self> {
        Self::from_resolved(&self.view.resource(key, self.ctx)?, self.ctx)
    }

    /// The resource `r` (written in this resource's file) names.
    pub fn follow(&self, r: &ResourceRef) -> Option<Self> {
        Self::from_resolved(&self.ctx.resolve(self.file, r)?, self.ctx)
    }

    /// The resource a reference value (written in this resource's file) names.
    pub fn follow_value(&self, value: &GodotVariant) -> Option<Self> {
        match value {
            GodotVariant::Resource(r) => self.follow(r),
            _ => None,
        }
    }

    /// The file an `ExtResource` value names.
    pub fn external_path(&self, value: &GodotVariant) -> Option<ResPath> {
        let GodotVariant::Resource(r) = value else {
            return None;
        };
        match self.ctx.resolve(self.file, r)? {
            Resolved::External { path, .. } => Some(path),
            Resolved::Internal { .. } => None,
        }
    }

    /// A number, `default` when absent or not a number.
    pub fn float(&self, key: &str, default: f64) -> f64 {
        self.get(key).and_then(number).unwrap_or(default)
    }

    /// An integer, `default` when absent or not an integer.
    pub fn int(&self, key: &str, default: i64) -> i64 {
        self.get(key)
            .and_then(GodotVariant::as_int)
            .unwrap_or(default)
    }

    /// A bool, `default` when absent or not a bool.
    pub fn boolean(&self, key: &str, default: bool) -> bool {
        match self.get(key) {
            Some(GodotVariant::Bool(b)) => *b,
            _ => default,
        }
    }

    /// A `Color`, `default` when absent.
    pub fn color(&self, key: &str, default: [f64; 4]) -> [f64; 4] {
        match self.get(key) {
            Some(GodotVariant::Color(c)) => *c,
            _ => default,
        }
    }

    /// A `Vector2`, `default` when absent.
    pub fn vec2(&self, key: &str, default: [f64; 2]) -> [f64; 2] {
        match self.get(key) {
            Some(GodotVariant::Vector2(v)) => *v,
            _ => default,
        }
    }

    /// A `Vector3`, `default` when absent.
    pub fn vec3(&self, key: &str, default: [f64; 3]) -> [f64; 3] {
        match self.get(key) {
            Some(GodotVariant::Vector3(v)) => *v,
            _ => default,
        }
    }

    /// The file name of the script the resource carries (`script = ExtResource(...)`).
    pub fn script_file(&self) -> Option<String> {
        let path = self.external_path(self.get("script")?)?;
        path.relative().rsplit('/').next().map(str::to_owned)
    }

    /// The resources an array property lists, in order (items that don't resolve are skipped).
    pub fn list(&self, key: &str) -> Vec<Self> {
        self.get(key)
            .and_then(GodotVariant::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(|v| self.follow_value(v))
            .collect()
    }

    /// Reports every property not in `read` (each an entry at `<prefix>/<key>` whose severity
    /// and reason `judge` gives) and keeps their values in an `Unknown` component named
    /// `<type>:properties`.
    pub fn keep_unread(
        &self,
        read: &BTreeSet<&str>,
        prefix: &str,
        category: ReportCategory,
        judge: &dyn Fn(&str) -> (Severity, String),
        out: &mut MappedNode,
    ) {
        let mut raw = serde_json::Map::new();
        for p in self.properties {
            if read.contains(p.key.as_str()) || raw.contains_key(&p.key) {
                continue;
            }
            let at = format!("{prefix}/{}", p.key);
            let (severity, why) = judge(&p.key);
            out.note(severity, category, &at, &at, why);
            raw.insert(p.key.clone(), raw_json(&p.value));
        }
        if !raw.is_empty() {
            out.components.push(IxComponent::Unknown {
                source_type: format!("{}:properties", self.type_name),
                raw: serde_json::Value::Object(raw),
            });
        }
    }
}
