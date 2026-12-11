//! Property tracks (since 1.17, M21 21.20): each interchange property becomes the engine
//! component field its node's lowering writes (`Transform`, `Hidden`, the light components,
//! `VfxEffect`, and since 1.20 `MaterialParams`), with the same unit conversions; what has no
//! field is reported `Dropped`.

use concordia_assets::{
    EulerAxis, Interp, MaterialParams, ParamValue, PropertyKey, PropertyTrack, Tangent, TrackKind,
    TrackValue,
};
use concordia_material_graph::is_node_name;
use concordia_reflect::Reflect;
use concordia_render_types::{DirectionalLight, PointLight, SpotLight};
use concordia_scene::builtin::{Hidden, Transform};
use concordia_sparx::engine::VfxEffect;

use super::ctx::{Ctx, entry};
use super::light::{Want, unit_scale};
use crate::model::{
    IxAnimProperty, IxLightType, IxLightUnit, IxPropertyKey, IxPropertyTrack, IxPropertyValue,
    IxTrackInterpolation,
};
use crate::report::{ReportCategory, Severity, SourceRef};

/// The engine's property tracks for `tracks`; the ones that don't lower are reported at `at`.
pub(crate) fn property_tracks(
    tracks: &[IxPropertyTrack],
    clip: &str,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Vec<PropertyTrack> {
    let mut out = Vec::new();
    for t in tracks {
        match lowered(t) {
            Ok((track, note)) => {
                if let Some(message) = note {
                    report(
                        ctx,
                        Severity::Approximated,
                        at,
                        &format!("{clip}: {}: {message}", t.node),
                    );
                }
                out.push(track);
            }
            Err(why) => report(
                ctx,
                Severity::Dropped,
                at,
                &format!("{clip}: {}: {why}", t.node),
            ),
        }
    }
    out
}

fn report(ctx: &mut Ctx<'_>, severity: Severity, at: &SourceRef, message: &str) {
    ctx.report(entry(
        severity,
        ReportCategory::Animation,
        at.clone(),
        "property_track",
        message.to_owned(),
    ));
}

/// Where a property lands: the component, the field, the track kind, and each number's factor.
struct Field {
    component: &'static str,
    field: String,
    kind: TrackKind,
    scale: f64,
    negate_bools: bool,
    note: Option<String>,
}

/// One track as the engine's, with an approximation to report, or why it can't lower.
fn lowered(t: &IxPropertyTrack) -> Result<(PropertyTrack, Option<String>), String> {
    let f = field(&t.property, t.element)?;
    let keys = t
        .keys
        .iter()
        .map(|k| key(k, &f))
        .collect::<Result<Vec<_>, _>>()?;
    let track = PropertyTrack {
        path: t.node.clone(),
        component: f.component.to_owned(),
        field: f.field,
        kind: f.kind,
        interp: match t.interpolation {
            IxTrackInterpolation::Nearest => Interp::Constant,
            IxTrackInterpolation::Linear => Interp::Linear,
            IxTrackInterpolation::Cubic => Interp::Cubic,
        },
        wrap: t.angle,
        keys,
    };
    track
        .check()
        .map_err(|e| format!("the {:?} track is invalid: {e}", t.property))?;
    Ok((track, f.note))
}

fn key(k: &IxPropertyKey, f: &Field) -> Result<PropertyKey, String> {
    let value = match &k.value {
        IxPropertyValue::Bool(b) => TrackValue::Bool(*b != f.negate_bools),
        IxPropertyValue::Numbers(v) => {
            TrackValue::Numbers(v.iter().map(|x| (x * f.scale) as f32).collect())
        }
    };
    Ok(PropertyKey {
        time: k.time as f32,
        value,
        tangents: k
            .tangents
            .iter()
            .map(|m| {
                let m = (m * f.scale) as f32;
                Tangent::User(m, m)
            })
            .collect(),
    })
}

/// The engine field `property` (or its `element`) lands in.
fn field(property: &IxAnimProperty, element: Option<u8>) -> Result<Field, String> {
    let plain = |component: &'static str, field: &str| Field {
        component,
        field: field.to_owned(),
        kind: TrackKind::Numbers,
        scale: 1.0,
        negate_bools: false,
        note: None,
    };
    let at = |base: &str| match element {
        Some(i) => format!("{base}/{i}"),
        None => base.to_owned(),
    };
    let transform = Transform::type_info().name;
    Ok(match property {
        IxAnimProperty::Translation => plain(transform, &at("/translation")),
        IxAnimProperty::Scale => plain(transform, &at("/scale")),
        IxAnimProperty::Rotation if element.is_none() => Field {
            kind: TrackKind::Quaternion,
            ..plain(transform, "/rotation")
        },
        IxAnimProperty::Rotation => {
            return Err("one element of a quaternion rotation has no field".to_owned());
        }
        IxAnimProperty::EulerRotation(order) => Field {
            kind: match element.map(axis).transpose()? {
                Some(a) => TrackKind::EulerAngle(*order, a),
                None => TrackKind::Euler(*order),
            },
            ..plain(transform, "/rotation")
        },
        IxAnimProperty::Visible => Field {
            kind: TrackKind::Discrete,
            negate_bools: true,
            ..plain(Hidden::type_info().name, "")
        },
        IxAnimProperty::Emitting => Field {
            kind: TrackKind::Discrete,
            ..plain(VfxEffect::type_info().name, "/playing")
        },
        IxAnimProperty::LightColor { light } => {
            let (component, _, _) = light_field(*light);
            plain(component, &at("/color"))
        }
        IxAnimProperty::LightIntensity { light, unit } => light_intensity(*light, unit)?,
        IxAnimProperty::MaterialParameter { name, width } => {
            if element.is_some_and(|e| *width == 1 || e >= *width) {
                return Err(format!("parameter {name:?} has no element {element:?}"));
            }
            let f = material_parameter(name, *width)?;
            Field {
                field: at(&f.field),
                ..f
            }
        }
    })
}

/// A per-instance material parameter: the variant inside `MaterialParams`' value of `name`.
fn material_parameter(name: &str, width: u8) -> Result<Field, String> {
    if !is_node_name(name) {
        return Err(format!(
            "per-instance parameter {name:?} is not a valid name (letters, digits, '_' and '-')"
        ));
    }
    let variant = ParamValue::variant_name(width).ok_or_else(|| {
        format!("per-instance parameter {name:?} is {width} numbers wide, not 1-4")
    })?;
    Ok(Field {
        component: MaterialParams::type_info().name,
        field: format!("/values/{name}/{variant}"),
        kind: TrackKind::Numbers,
        scale: 1.0,
        negate_bools: false,
        note: None,
    })
}

fn axis(element: u8) -> Result<EulerAxis, String> {
    match element {
        0 => Ok(EulerAxis::X),
        1 => Ok(EulerAxis::Y),
        2 => Ok(EulerAxis::Z),
        e => Err(format!("an Euler rotation has no element {e}")),
    }
}

/// A light's component, intensity field and the unit it wants.
fn light_field(light: IxLightType) -> (&'static str, &'static str, Want) {
    match light {
        IxLightType::Directional => (
            DirectionalLight::type_info().name,
            "/illuminance_lux",
            Want::Lux,
        ),
        IxLightType::Point => (
            PointLight::type_info().name,
            "/intensity_lumens",
            Want::Lumens,
        ),
        IxLightType::Spot => (
            SpotLight::type_info().name,
            "/intensity_lumens",
            Want::Lumens,
        ),
    }
}

/// A light's intensity field, scaled to its unit as a static light's is.
fn light_intensity(light: IxLightType, unit: &IxLightUnit) -> Result<Field, String> {
    let (component, field, want) = light_field(light);
    let scale = unit_scale(unit, want)
        .ok_or_else(|| format!("a {light:?} light's intensity in {unit:?} has no engine unit"))?;
    let note = match unit {
        IxLightUnit::Unitless { source_pipeline } => Some(format!(
            "unitless intensity keys from {source_pipeline} converted at {scale} per unit"
        )),
        _ => None,
    };
    Ok(Field {
        component,
        field: field.to_owned(),
        kind: TrackKind::Numbers,
        scale,
        negate_bools: false,
        note,
    })
}
