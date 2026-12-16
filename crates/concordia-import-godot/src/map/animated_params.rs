//! Per-instance material parameters that animation tracks key: a node's
//! `instance_shader_parameters/<name>` and its material's `albedo_color`. A track writes the
//! node's `MaterialParams` value, so the node gets one holding the parameter's default, and a
//! material colour becomes a per-instance parameter its material declares (21.10's
//! `MaterialParams`, reused). Applied once every scene and material is mapped.

use std::collections::BTreeMap;

use concordia_assets::{MaterialParams, ParamValue};
use concordia_interchange::{
    IxComponent, IxId, IxInstanceParameter, IxMaterial, IxPbrInput, IxScene, ReportCategory,
    ReportEntry, Severity, SourceRef,
};

use super::scene::entry;

/// A per-instance parameter a property track keys on one node.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimatedParam {
    /// The node's path in its scene.
    pub node: String,
    /// The material that must declare the parameter (none: its shader already does).
    pub material: Option<IxId>,
    /// The parameter; a material's colour takes its default from the mapped material.
    pub parameter: IxInstanceParameter,
}

/// An [`AnimatedParam`] of the scene `scene`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SceneParam {
    /// The scene's id.
    pub scene: IxId,
    /// The request.
    pub param: AnimatedParam,
}

/// Declares each requested parameter on its material and gives each node a `MaterialParams`
/// holding it; what can't be declared is reported.
pub(crate) fn apply(
    requests: &[SceneParam],
    scenes: &mut [IxScene],
    materials: &mut BTreeMap<String, IxMaterial>,
    report: &mut Vec<ReportEntry>,
) {
    for r in requests {
        let mut parameter = r.param.parameter.clone();
        if let Some(material) = &r.param.material {
            match declare(materials.get_mut(material.as_str()), &parameter) {
                Ok(default) => parameter.default = default,
                Err(why) => {
                    report.push(dropped(&r.scene, &r.param, material, &why));
                    continue;
                }
            }
        }
        let node = scenes
            .iter_mut()
            .filter(|s| s.id == r.scene)
            .flat_map(|s| s.nodes.iter_mut())
            .find(|n| n.id.as_str() == r.param.node);
        if let Some(node) = node {
            hold(&mut node.components, &parameter);
        }
    }
}

/// Declares `parameter` on `material` (once per name), returning the default it holds there.
fn declare(
    material: Option<&mut IxMaterial>,
    parameter: &IxInstanceParameter,
) -> Result<ParamValue, String> {
    let m = material.ok_or("it is not a material the import writes (e.g. the default one)")?;
    if m.from_model.is_some() || m.slang.is_some() {
        return Err(
            "its material comes from a model or translated Slang, which declares its \
                    own parameters"
                .to_owned(),
        );
    }
    let pbr = m
        .model
        .as_ref()
        .ok_or("its material has no PBR inputs a per-instance parameter can drive")?;
    let default = match parameter.drives {
        Some(IxPbrInput::BaseColor) => ParamValue::Color(pbr.base_color),
        _ => parameter.default,
    };
    if !m
        .instance_parameters
        .iter()
        .any(|p| p.name == parameter.name)
    {
        m.instance_parameters.push(IxInstanceParameter {
            default,
            ..parameter.clone()
        });
    }
    Ok(default)
}

/// Adds `parameter`'s default to the node's `MaterialParams` (a value it sets is kept).
fn hold(components: &mut Vec<IxComponent>, parameter: &IxInstanceParameter) {
    let existing = components.iter_mut().find_map(|c| match c {
        IxComponent::MaterialParams(p) => Some(p),
        _ => None,
    });
    let params = match existing {
        Some(p) => p,
        None => {
            components.push(IxComponent::MaterialParams(MaterialParams::default()));
            match components.last_mut() {
                Some(IxComponent::MaterialParams(p)) => p,
                _ => return,
            }
        }
    };
    params
        .values
        .entry(parameter.name.clone())
        .or_insert(parameter.default);
}

fn dropped(scene: &IxId, param: &AnimatedParam, material: &IxId, why: &str) -> ReportEntry {
    entry(
        Severity::Dropped,
        ReportCategory::Animation,
        SourceRef {
            file: scene.to_string(),
            object: param.node.clone(),
            property_path: param.parameter.name.clone(),
        },
        "material_track",
        format!(
            "a track keys {} of material {material}, but {why}; the track has no effect",
            param.parameter.name
        ),
    )
}
