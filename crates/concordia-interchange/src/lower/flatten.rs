//! Instances flattened into plain nodes (ADR-0122): a variant starts from its base, then the
//! variant's and the instance's overrides apply in document order. Instanced nodes get the id
//! `<instance>/<prefab node>`; with one prefab root, the instance node is that root.

use std::collections::BTreeMap;

use super::ctx::{Ctx, entry, source};
use crate::model::{
    IxComponent, IxComponentRemoval, IxNode, IxOverride, IxPrefab, IxPrefabInstance, IxTrs,
};
use crate::provenance::UnmappedItem;
use crate::report::{ReportCategory, Severity};

/// A node after flattening.
#[derive(Debug, Clone)]
pub(crate) struct FlatNode {
    /// Its id in its scene or prefab (instanced: `<instance>/<prefab node>`).
    pub id: String,
    /// Its parent's id there.
    pub parent: Option<String>,
    /// The node, with overrides applied and its instance expanded.
    pub node: IxNode,
    /// The prefabs it was instanced from, outermost first.
    pub instance_of: Vec<String>,
    /// Changes that could not apply, kept for provenance.
    pub unmapped: Vec<UnmappedItem>,
    /// The parent it had in the source, when lowering lifted it to the root (bodies).
    pub hoisted_from: Option<String>,
}

/// Unmapped items by prefab-local node id.
type Notes = BTreeMap<String, Vec<UnmappedItem>>;

/// How ids and parents resolve inside one prefab instance.
#[derive(Clone, Default)]
struct Scope {
    prefix: String,
    alias: Option<(String, String)>,
    root_parent: Option<String>,
    instance_of: Vec<String>,
    stack: Vec<String>,
}

impl Scope {
    fn full(&self, local: &str) -> String {
        match &self.alias {
            Some((from, to)) if from == local => to.clone(),
            _ => format!("{}{local}", self.prefix),
        }
    }
}

/// Flattens scenes' and prefabs' node lists.
pub(crate) struct Flattener<'d> {
    prefabs: BTreeMap<&'d str, &'d IxPrefab>,
}

impl<'d> Flattener<'d> {
    pub fn new(prefabs: &'d [IxPrefab]) -> Self {
        Self {
            prefabs: prefabs.iter().map(|p| (p.id.as_str(), p)).collect(),
        }
    }

    /// A scene's nodes, flattened.
    pub fn scene(&self, container: &str, nodes: &[IxNode], ctx: &mut Ctx<'_>) -> Vec<FlatNode> {
        let mut out = Vec::new();
        self.nodes(
            container,
            nodes.to_vec(),
            Notes::new(),
            &Scope::default(),
            ctx,
            &mut out,
        );
        out
    }

    /// A prefab's own nodes (its variant chain applied), flattened.
    pub fn prefab(&self, prefab: &str, ctx: &mut Ctx<'_>) -> Vec<FlatNode> {
        let mut out = Vec::new();
        let stack = vec![prefab.to_owned()];
        if let Some((list, mut notes)) = self.effective(prefab, &stack, ctx) {
            let orphans = notes.remove("").unwrap_or_default();
            let scope = Scope {
                stack,
                ..Scope::default()
            };
            self.nodes(prefab, list, notes, &scope, ctx, &mut out);
            if let Some(first) = out.first_mut() {
                first.unmapped.extend(orphans);
            }
        }
        out
    }

    fn nodes(
        &self,
        container: &str,
        list: Vec<IxNode>,
        mut notes: Notes,
        scope: &Scope,
        ctx: &mut Ctx<'_>,
        out: &mut Vec<FlatNode>,
    ) {
        for mut n in list {
            let full = scope.full(n.id.as_str());
            let parent = match &n.parent {
                Some(p) => Some(scope.full(p.as_str())),
                None => scope.root_parent.clone(),
            };
            let unmapped = notes.remove(n.id.as_str()).unwrap_or_default();
            let flat = FlatNode {
                id: full,
                parent,
                node: IxNode {
                    prefab_instance: None,
                    ..n.clone()
                },
                instance_of: [&scope.instance_of[..], &n.instance_of[..]].concat(),
                unmapped,
                hoisted_from: None,
            };
            match n.prefab_instance.take() {
                Some(instance) => self.instance(container, flat, &instance, scope, ctx, out),
                None => out.push(flat),
            }
        }
    }

    /// Expands one instance node.
    fn instance(
        &self,
        container: &str,
        mut flat: FlatNode,
        instance: &IxPrefabInstance,
        scope: &Scope,
        ctx: &mut Ctx<'_>,
        out: &mut Vec<FlatNode>,
    ) {
        let prefab = instance.prefab.as_str();
        let blocked = |ctx: &mut Ctx<'_>, why: String| {
            ctx.report(entry(
                Severity::Blocked,
                ReportCategory::Prefab,
                source(container, &flat.id, "prefab_instance"),
                "instance",
                why,
            ));
        };
        if scope.stack.iter().any(|p| p == prefab) {
            blocked(
                ctx,
                format!(
                    "instancing {prefab} here would be a cycle ({}); the node imports without it",
                    scope.stack.join(" -> ")
                ),
            );
            out.push(flat);
            return;
        }
        let mut stack = scope.stack.clone();
        stack.push(prefab.to_owned());
        let Some((mut list, mut notes)) = self.effective(prefab, &stack, ctx) else {
            blocked(
                ctx,
                format!("prefab {prefab} is not in the document; the node imports without it"),
            );
            out.push(flat);
            return;
        };
        let orphans = changes(
            &mut list,
            &mut notes,
            Changes {
                overrides: &instance.overrides,
                removed: &instance.removed_components,
                added: &instance.added_nodes,
            },
            (container, &flat.id),
            ctx,
        );
        flat.unmapped.extend(orphans);
        flat.unmapped.extend(notes.remove("").unwrap_or_default());
        let mut instance_of = scope.instance_of.clone();
        instance_of.push(prefab.to_owned());
        let mut child = Scope {
            prefix: format!("{}/", flat.id),
            alias: None,
            root_parent: Some(flat.id.clone()),
            instance_of: instance_of.clone(),
            stack,
        };
        let roots: Vec<usize> = (0..list.len())
            .filter(|&i| list[i].parent.is_none())
            .collect();
        if let [root] = roots[..]
            && list[root].prefab_instance.is_none()
        {
            let root = list.remove(root);
            child.alias = Some((root.id.as_str().to_owned(), flat.id.clone()));
            flat.node.components.extend(root.components);
            flat.unmapped
                .extend(notes.remove(root.id.as_str()).unwrap_or_default());
            flat.instance_of = instance_of;
        }
        out.push(flat);
        self.nodes(container, list, notes, &child, ctx, out);
    }

    /// A prefab's node list with its variant chain applied.
    fn effective(
        &self,
        id: &str,
        stack: &[String],
        ctx: &mut Ctx<'_>,
    ) -> Option<(Vec<IxNode>, Notes)> {
        let prefab = self.prefabs.get(id)?;
        let (mut list, mut notes) = match &prefab.variant_of {
            None => (Vec::new(), Notes::new()),
            Some(base)
                if stack[..stack.len().saturating_sub(1)].contains(&base.0) || base.0 == id =>
            {
                ctx.report(entry(
                    Severity::Blocked,
                    ReportCategory::Prefab,
                    source(id, "", "variant_of"),
                    "variant_cycle",
                    format!(
                        "{id} is a variant of {base}, which leads back to it; its base is ignored"
                    ),
                ));
                (Vec::new(), Notes::new())
            }
            Some(base) => {
                let mut deeper = stack.to_vec();
                deeper.push(base.0.clone());
                match self.effective(base.as_str(), &deeper, ctx) {
                    Some(found) => found,
                    None => {
                        ctx.report(entry(
                            Severity::Blocked,
                            ReportCategory::Prefab,
                            source(id, "", "variant_of"),
                            "variant_base",
                            format!("base prefab {base} is not in the document"),
                        ));
                        (Vec::new(), Notes::new())
                    }
                }
            }
        };
        list.extend(prefab.nodes.iter().cloned());
        let orphans = changes(
            &mut list,
            &mut notes,
            Changes {
                overrides: &prefab.overrides,
                removed: &prefab.removed_components,
                added: &prefab.added_nodes,
            },
            (id, ""),
            ctx,
        );
        notes.entry(String::new()).or_default().extend(orphans);
        Some((list, notes))
    }
}

/// A prefab's or instance's changes to its node list.
struct Changes<'a> {
    overrides: &'a [IxOverride],
    removed: &'a [IxComponentRemoval],
    added: &'a [IxNode],
}

/// Applies overrides in order, then removals, then added nodes; returns what couldn't attach
/// to a node (a missing target), for the instance's provenance.
fn changes(
    list: &mut Vec<IxNode>,
    notes: &mut Notes,
    c: Changes<'_>,
    (file, scope): (&str, &str),
    ctx: &mut Ctx<'_>,
) -> Vec<UnmappedItem> {
    let object = |target: &str| match scope.is_empty() {
        true => target.to_owned(),
        false => format!("{scope}/{target}"),
    };
    let mut orphans = Vec::new();
    for o in c.overrides {
        let target = o.target.as_str();
        let problem = match list.iter_mut().find(|n| n.id.as_str() == target) {
            Some(node) => apply_override(node, o).err(),
            None => Some(format!("no node {target} in the prefab")),
        };
        if let Some(problem) = problem {
            let item = ctx.drop_item(
                entry(
                    Severity::Dropped,
                    ReportCategory::Prefab,
                    source(file, &object(target), &o.property_path),
                    "override",
                    format!(
                        "override of {} on {target} was not applied: {problem}",
                        o.property_path
                    ),
                ),
                serde_json::to_value(o).unwrap_or_default(),
            );
            match list.iter().any(|n| n.id.as_str() == target) {
                true => notes.entry(target.to_owned()).or_default().push(item),
                false => orphans.push(item),
            }
        }
    }
    for r in c.removed {
        let found = list
            .iter_mut()
            .find(|n| n.id == r.target)
            .filter(|n| (r.index as usize) < n.components.len());
        match found {
            Some(node) => node.components[r.index as usize] = removed_marker(),
            None => {
                ctx.report(entry(
                    Severity::Info,
                    ReportCategory::Prefab,
                    source(
                        file,
                        &object(r.target.as_str()),
                        &format!("components[{}]", r.index),
                    ),
                    "removal",
                    "removal names no component; nothing was removed",
                ));
            }
        }
    }
    for n in &mut *list {
        n.components.retain(|c| !is_removed_marker(c));
    }
    list.extend(c.added.iter().cloned());
    orphans
}

/// Removals mark first, so indices keep naming the source list while several apply.
const REMOVED: &str = "concordia.removed";

fn removed_marker() -> IxComponent {
    IxComponent::Unknown {
        source_type: REMOVED.to_owned(),
        raw: serde_json::Value::Null,
    }
}

fn is_removed_marker(c: &IxComponent) -> bool {
    matches!(c, IxComponent::Unknown { source_type, raw } if source_type == REMOVED && raw.is_null())
}

/// Sets one property; `Err` says why it can't.
fn apply_override(node: &mut IxNode, o: &IxOverride) -> Result<(), String> {
    fn parse<T: serde::de::DeserializeOwned>(v: &serde_json::Value) -> Result<T, String> {
        serde_json::from_value(v.clone()).map_err(|e| format!("value {v} doesn't fit: {e}"))
    }
    let v = &o.value;
    match o.property_path.as_str() {
        "name" => node.name = parse(v)?,
        "active" => node.active = parse(v)?,
        "visible" => node.visible = parse(v)?,
        "tags" => node.tags = parse(v)?,
        "layer" => node.layer = parse(v)?,
        "transform" => node.transform = parse::<IxTrs>(v)?,
        "transform.translation" => node.transform.translation = parse(v)?,
        "transform.rotation" => node.transform.rotation = parse(v)?,
        "transform.scale" => node.transform.scale = parse(v)?,
        path => {
            let index = path
                .strip_prefix("components[")
                .and_then(|rest| rest.strip_suffix(']'))
                .and_then(|i| i.parse::<usize>().ok())
                .ok_or_else(|| format!("unsupported property path {path:?}"))?;
            let slot = node
                .components
                .get_mut(index)
                .ok_or_else(|| format!("the node has no component {index}"))?;
            *slot = parse(v)?;
        }
    }
    Ok(())
}
