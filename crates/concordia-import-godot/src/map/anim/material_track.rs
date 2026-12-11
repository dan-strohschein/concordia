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
use crate::map::view::NodeView;

/// The material colour that maps, as the per-instance parameter's name.
const ALBEDO: &str = "albedo_color";
/// A mesh's per-surface material overrides.
const SURFACE_OVERRIDE: &str = "surface_material_override/";
/// A geometry's material for every surface.
const OVERRIDE: &str = "material_override";
/// What a material colour track changes that Godot's doesn't.
const SHARED: &str = "Godot changes the material itself (every node sharing it); here the \
                      animated node's own per-instance base colour changes";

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
    let mut target = param_target(node, &parameter, 4, true, element, Some(material));
    target.note = Some(SHARED);
    Ok(target)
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
