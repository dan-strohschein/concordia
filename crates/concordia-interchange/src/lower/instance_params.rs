//! Per-instance parameters (since 1.14, M21 21.10): a stand-in's declared parameters become
//! `instance.*` shader-graph nodes driving the PBR inputs they stand for, and a node's
//! `MaterialParams` becomes the engine component. Values its materials can't use are reported.

use std::collections::{BTreeMap, BTreeSet};

use concordia_assets::{Material, MaterialParams, ParamValue};
use concordia_graph::{Input, Literal, Node};
use concordia_material_graph::{ShaderGraph, is_node_name};

use super::ctx::{Ctx, entry, source};
use super::entity::{Lowered, named};
use crate::model::{IxInstanceParameter, IxPbrInput};
use crate::report::{ReportCategory, Severity, SourceRef};

/// The per-instance parameters each lowered material declares, by interchange material id.
pub(crate) type Declared = BTreeMap<String, BTreeSet<String>>;

/// The shader graph declaring `params` on the slab `slab` of material `id` (`None`: none land),
/// and the names that landed. Parameters the stand-in can't use are reported.
pub(crate) fn instance_graph(
    id: &str,
    params: &[IxInstanceParameter],
    slab: &str,
    ctx: &mut Ctx<'_>,
) -> (Option<ShaderGraph>, BTreeSet<String>) {
    let mut graph = ShaderGraph::default();
    let mut landed = BTreeSet::new();
    for p in params {
        match drive(p) {
            Ok((field, output)) => {
                graph.nodes.insert(p.name.clone(), node(&p.default));
                graph.drives.insert(
                    format!("{slab}.{field}"),
                    Input::Link(p.name.clone(), output.to_owned()),
                );
                landed.insert(p.name.clone());
            }
            Err(why) => report_unused(id, p, &why, ctx),
        }
    }
    ((!graph.is_empty()).then_some(graph), landed)
}

/// The per-instance parameters `material`'s compiled shader graph declares (a translated
/// shader's stand-in declares those its code reads).
pub(crate) fn declared_by(material: &Material) -> BTreeSet<String> {
    let Ok(Some(program)) = material.shader_program() else {
        return BTreeSet::new();
    };
    program
        .instance_params()
        .iter()
        .map(|p| p.name.clone())
        .collect()
}

/// Reports a declared parameter the stand-in can't use.
fn report_unused(id: &str, p: &IxInstanceParameter, why: &str, ctx: &mut Ctx<'_>) {
    ctx.report(
        entry(
            Severity::Approximated,
            ReportCategory::Material,
            source("", id, &p.name),
            "instance_parameter",
            format!(
                "per-instance parameter {:?} {why}; instances' values for it are ignored",
                p.name
            ),
        )
        .with_fallback("the material's value"),
    );
}

/// The slab field `p` drives and the node output it reads, or why it can't drive one.
fn drive(p: &IxInstanceParameter) -> Result<(&'static str, &'static str), String> {
    if !is_node_name(&p.name) {
        return Err("is not a valid node name (letters, digits, '_' and '-')".into());
    }
    let Some(input) = p.drives else {
        return Err("stands for no PBR input the stand-in has".into());
    };
    match (input, p.default) {
        (IxPbrInput::BaseColor, ParamValue::Color(_) | ParamValue::Vec3(_)) => {
            Ok(("base_color", "out"))
        }
        (IxPbrInput::Emissive, ParamValue::Color(_)) => Ok(("emissive", "rgb")),
        (IxPbrInput::Emissive, ParamValue::Vec3(_)) => Ok(("emissive", "out")),
        (IxPbrInput::Metallic, ParamValue::Float(_)) => Ok(("metallic", "out")),
        (IxPbrInput::Roughness, ParamValue::Float(_)) => Ok(("roughness", "out")),
        (input, v) => Err(format!(
            "is a {}-number value; {input:?} takes another width",
            v.width()
        )),
    }
}

/// The `instance.*` node holding `default`.
fn node(default: &ParamValue) -> Node {
    let (op, value) = match *default {
        ParamValue::Float(x) => ("instance.float", Literal::Float(f64::from(x))),
        ParamValue::Vec2(v) => ("instance.vec2", Literal::Vec2(v)),
        ParamValue::Vec3(v) => ("instance.vec3", Literal::Vec3(v)),
        ParamValue::Color(c) => ("instance.color", Literal::Vec4(c)),
    };
    Node {
        op: op.to_owned(),
        inputs: BTreeMap::from([("value".to_owned(), Input::Value(value))]),
    }
}

/// A node's `MaterialParams`: the component, with each value no material of the node declares
/// reported (it is kept: a material changed later may use it).
pub(crate) fn material_params(
    params: &MaterialParams,
    materials: &[&str],
    declared: &Declared,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let known: BTreeSet<&str> = materials
        .iter()
        .filter_map(|m| declared.get(*m))
        .flatten()
        .map(String::as_str)
        .collect();
    for name in params.values.keys().filter(|n| !known.contains(n.as_str())) {
        ctx.report(
            entry(
                Severity::Dropped,
                ReportCategory::Material,
                at.clone(),
                "instance_parameter",
                format!(
                    "per-instance value {name:?} names no per-instance parameter of the node's \
                     material ({}); it is kept but has no effect",
                    match known.is_empty() {
                        true => "it declares none".to_owned(),
                        false => format!(
                            "it declares {}",
                            known.iter().copied().collect::<Vec<_>>().join(", ")
                        ),
                    }
                ),
            )
            .with_fallback("the material's value"),
        );
    }
    Lowered::Mapped(vec![named(params.clone())])
}
