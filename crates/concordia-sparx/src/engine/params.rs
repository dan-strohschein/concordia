//! `VfxEffect.params` overrides: their checks against the effect and the reflected components
//! (`Bind`), and how an extracted instance resolves them into the values the `game_params` and
//! `transform` interfaces bind (ADR-0243 items 3 and 8).

use std::collections::BTreeMap;

use concordia_core::math::Mat4;
use concordia_core::suggest::did_you_mean;
use concordia_reflect::TypeRegistry;

use crate::engine::EffectInstance;
use crate::format::{AttrType, Effect, ParamValue, Value};
use crate::interface::{InstanceInputs, bound_value, check_bind_path};
use crate::validate::{VfxDiagnostic, pointer};

/// Every problem in an entity's parameter overrides, against `effect` and, for `Bind(..)`, the
/// components `registry` reflects (`Schema` diagnostics pathed `/params/<name>`).
pub fn check_effect_params(
    params: &BTreeMap<String, ParamValue>,
    effect: &Effect,
    registry: &TypeRegistry,
) -> Vec<VfxDiagnostic> {
    let mut out = Vec::new();
    for (name, value) in params {
        let at = pointer(&["params", name]);
        let Some(default) = effect.params.get(name) else {
            let suggestion = did_you_mean(name, effect.params.keys().map(String::as_str))
                .first()
                .map(|b| format!("did you mean `{b}`?"));
            out.push(
                VfxDiagnostic::schema(&at, format!("the effect has no parameter `{name}`"))
                    .suggesting(suggestion),
            );
            continue;
        };
        let ty = default.ty();
        match value {
            ParamValue::Lit(v) if v.ty() != ty => out.push(VfxDiagnostic::schema(
                format!("{at}/Lit"),
                format!("parameter `{name}` is {ty:?}, found {:?}", v.ty()),
            )),
            ParamValue::Bind(path) => {
                if let Err(e) = check_bind_path(registry, path, ty) {
                    out.push(
                        VfxDiagnostic::schema(
                            format!("{at}/Bind"),
                            format!("the binding of parameter `{name}`: {e}"),
                        )
                        .suggesting(Some(
                            "bind `Component/field`: a registered component's name, then a JSON \
                             Pointer to a number or vector field of the parameter's type"
                                .into(),
                        )),
                    );
                }
            }
            ParamValue::Entity(_) if ty != AttrType::U32 => out.push(VfxDiagnostic::schema(
                format!("{at}/Entity"),
                format!("parameter `{name}` is {ty:?}; an entity fills a U32 parameter"),
            )),
            ParamValue::Curve(_) | ParamValue::Texture(_) | ParamValue::Param { .. } => {
                out.push(VfxDiagnostic::schema(
                    &at,
                    format!(
                        "parameter `{name}` can't be overridden by a curve, texture or parameter"
                    ),
                ))
            }
            _ => {}
        }
    }
    out
}

/// The instance's effect parameters this frame, in name order: a literal override of the right
/// type, a bound field read this tick, an entity's index among the `Entity` parameters, or the
/// effect's default.
pub fn resolve_params(effect: &Effect, instance: &EffectInstance) -> BTreeMap<String, Value> {
    effect
        .params
        .iter()
        .map(|(name, default)| {
            let ty = default.ty();
            let value = match instance.params.get(name) {
                Some(ParamValue::Lit(v)) if v.ty() == ty => *v,
                Some(ParamValue::Bind(path)) => instance
                    .bound
                    .get(name)
                    .and_then(|json| bound_value(json, path, ty).ok())
                    .unwrap_or(*default),
                Some(ParamValue::Entity(_)) if ty == AttrType::U32 => instance
                    .entities
                    .keys()
                    .position(|k| k == name)
                    .map_or(*default, |i| Value::U32(i as u32)),
                _ => *default,
            };
            (name.clone(), value)
        })
        .collect()
}

/// The `transform` and `game_params` inputs of `instance` this frame, with its world matrix last
/// tick and the seconds since (`TransformHistory`).
pub fn instance_inputs(
    effect: &Effect,
    instance: &EffectInstance,
    previous_world: Mat4,
    tick_dt: f32,
) -> InstanceInputs {
    InstanceInputs {
        world: instance.world,
        previous_world,
        tick_dt,
        entities: instance.entities.clone(),
        params: resolve_params(effect, instance),
    }
}
