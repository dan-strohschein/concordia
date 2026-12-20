//! Tracks on material parameters: a `GeometryInstance3D`'s `instance_shader_parameters/<name>`
//! keys its per-instance value, and a material colour (`surface_material_override/<i>` or
//! `material_override`, `:albedo_color`) becomes a per-instance base colour its material
//! declares. Both write the node's `MaterialParams` (21.10), declared by
//! [`crate::map::animated_params`] once every material is mapped.

use concordia_assets::ParamValue;
use concordia_interchange::{IxAnimProperty, IxInstanceParameter, IxPbrInput};

use super::property::{Conv, Target};
use crate::map::animated_params::AnimatedParam;
use crate::map::instance_uniform::{PREFIX, param_value};
use crate::map::mappers::{material_ref, node_instance_uniforms};
use crate::map::view::{NodeView, Resolved};
use crate::text::GodotVariant;

/// The material colour that maps, as the per-instance parameter's name.
const ALBEDO: &str = "albedo_color";
/// A mesh's per-surface material overrides.
const SURFACE_OVERRIDE: &str = "surface_material_override/";
/// `Resource.resource_local_to_scene`.
const LOCAL_TO_SCENE: &str = "resource_local_to_scene";
/// A geometry's material for every surface.
const OVERRIDE: &str = "material_override";
/// A material colour track when other nodes of the same scene instance draw the material.
const SHARED: &str = "Godot changes the material itself, so the other nodes of this scene drawing \
                      it change too; here only the animated node's own per-instance base colour \
                      changes";
/// A material colour track on a material shared between scene instances (Godot's default).
const PER_INSTANCE: &str = "Godot changes the shared material itself, so every instance of the \
                            scene changes (no resource_local_to_scene); here only this instance's \
                            base colour changes, as an Unreal dynamic material instance's \
                            parameter does";

/// The target of a track on `property` (part `sub`) of `node` when that is a material
/// parameter; `None` when it isn't one.
pub(super) fn material_target(
    node: &NodeView<'_>,
    property: &str,
    sub: Option<&str>,
) -> Option<Result<Target, String>> {
    if let Some(name) = property.strip_prefix(PREFIX) {
        return Some(instance_parameter(node, name, sub));
    }
    let slot = property == OVERRIDE
        || property
            .strip_prefix(SURFACE_OVERRIDE)
            .is_some_and(|i| i.parse::<usize>().is_ok());
    slot.then(|| material_colour(node, property, sub))
}

/// A track on the node's value of an `instance uniform` its materials declare.
fn instance_parameter(
    node: &NodeView<'_>,
    name: &str,
    sub: Option<&str>,
) -> Result<Target, String> {
    let uniform = node_instance_uniforms(node)
        .into_iter()
        .find(|u| u.name == name)
        .ok_or_else(|| {
            format!(
                "{PREFIX}{name} is no instance uniform of the node's materials, so its type is \
                 unknown"
            )
        })?;
    let element = part(sub, uniform.width)?;
    let default = node
        .get(&format!("{PREFIX}{name}"))
        .and_then(|v| param_value(v, uniform.width, uniform.srgb))
        .unwrap_or_else(|| uniform.default_value());
    let parameter = IxInstanceParameter {
        default,
        ..uniform.parameter()
    };
    Ok(param_target(
        node,
        &parameter,
        uniform.width,
        uniform.srgb,
        element,
        None,
    ))
}

/// A track on a material's `albedo_color` (`sub`), which becomes a per-instance base colour.
fn material_colour(node: &NodeView<'_>, slot: &str, sub: Option<&str>) -> Result<Target, String> {
    let sub = sub.ok_or_else(|| {
        format!("it swaps the material {slot} names; material-swap tracks don't import")
    })?;
    let (property, rest) = match sub.split_once(':') {
        Some((p, e)) => (p, Some(e)),
        None => (sub, None),
    };
    if property != ALBEDO {
        return Err(format!(
            "material property {property} has no per-instance parameter (only {ALBEDO} maps, \
             onto a per-instance base colour)"
        ));
    }
    let material =
        material_ref(node, slot).ok_or_else(|| format!("{slot} names no material on the node"))?;
    let element = part(rest, 4)?;
    let parameter = IxInstanceParameter {
        name: ALBEDO.to_owned(),
        // The mapped material's base colour replaces it (`animated_params`).
        default: ParamValue::Color([1.0; 4]),
        drives: Some(IxPbrInput::BaseColor),
    };
    let shared = shared_in_instance(node, &material);
    let mut target = param_target(node, &parameter, 4, true, element, Some(material));
    match (shared, local_to_scene(node, slot)) {
        (true, _) => target.note = Some(SHARED),
        (false, false) => target.info = Some(PER_INSTANCE),
        // Godot duplicates the material for each instance and nothing else draws it: the same.
        (false, true) => {}
    }
    Ok(target)
}

/// Whether another node of `node`'s own scene instance draws `material`.
fn shared_in_instance(node: &NodeView<'_>, material: &concordia_interchange::IxId) -> bool {
    let home = instance_root(node, node.path);
    node.scene
        .iter()
        .filter(|n| n.path != node.path && instance_root(node, &n.path) == home)
        .filter_map(|n| node.at(&n.path))
        .any(|other| {
            other
                .properties
                .iter()
                .filter(|p| p.key == OVERRIDE || p.key.starts_with(SURFACE_OVERRIDE))
                .any(|p| material_ref(&other, &p.key).as_ref() == Some(material))
        })
}

/// The nearest node at or above `path` that instances a scene (`.` when none does).
fn instance_root<'p>(node: &NodeView<'_>, path: &'p str) -> &'p str {
    let mut at = path;
    loop {
        let instanced = node
            .scene
            .iter()
            .any(|n| n.path == at && !n.instances.is_empty());
        match (instanced, at.rfind('/')) {
            (true, _) => return at,
            (false, Some(i)) => at = &at[..i],
            (false, None) => return ".",
        }
    }
}

/// Whether the material `slot` names is `resource_local_to_scene` (Godot duplicates it for
/// each instance of the scene).
fn local_to_scene(node: &NodeView<'_>, slot: &str) -> bool {
    match node.resource(slot) {
        Some(Resolved::Internal { resource, .. }) => resource
            .properties
            .iter()
            .any(|p| p.key == LOCAL_TO_SCENE && p.value == GodotVariant::Bool(true)),
        _ => false,
    }
}

/// The target writing `parameter` (`width` numbers, sRGB colour when `srgb`) on `node`.
fn param_target(
    node: &NodeView<'_>,
    parameter: &IxInstanceParameter,
    width: u8,
    srgb: bool,
    element: Option<u8>,
    material: Option<concordia_interchange::IxId>,
) -> Target {
    Target {
        property: IxAnimProperty::MaterialParameter {
            name: parameter.name.clone(),
            width,
        },
        element,
        // One element's keys are single numbers; alpha is linear.
        conv: Conv::Param {
            width: if element.is_some() { 1 } else { width },
            srgb: srgb && element != Some(3),
        },
        param: Some(AnimatedParam {
            node: node.path.to_owned(),
            material,
            parameter: parameter.clone(),
        }),
        note: None,
        info: None,
    }
}

/// The element a `:x`/`:r`… part names in a value `width` wide (none: the whole value).
fn part(sub: Option<&str>, width: u8) -> Result<Option<u8>, String> {
    let Some(s) = sub else { return Ok(None) };
    let index = match s {
        "x" | "r" => 0,
        "y" | "g" => 1,
        "z" | "b" => 2,
        "w" | "a" => 3,
        _ => return Err(format!("part {s:?} names no element of the parameter")),
    };
    match width > 1 && index < width {
        true => Ok(Some(index)),
        false => Err(format!(
            "part {s:?} names no element of a {width}-number parameter"
        )),
    }
}

/// One key value as the parameter's numbers (a single number for one element).
pub(super) fn param_numbers(
    v: &crate::text::GodotVariant,
    width: u8,
    srgb: bool,
) -> Option<Vec<f64>> {
    let value = param_value(v, width, srgb)?;
    let n = usize::from(value.width());
    Some(
        value.components()[..n]
            .iter()
            .map(|x| f64::from(*x))
            .collect(),
    )
}
