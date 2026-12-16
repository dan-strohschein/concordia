//! Godot's per-instance shader parameters (M21 21.10, ADR-0440 point 5): a shader's
//! `instance uniform` declarations and a `GeometryInstance3D`'s `instance_shader_parameters/*`
//! values, as interchange per-instance parameters and `MaterialParams`.

use concordia_assets::{MaterialParams, ParamValue};
use concordia_interchange::{IxInstanceParameter, IxPbrInput};

use super::render_mode::{find_word, without_comments};
use super::value::{number, srgb_to_linear};
use crate::text::GodotVariant;

/// The node property prefix holding per-instance values.
pub(crate) const PREFIX: &str = "instance_shader_parameters/";

/// One `instance uniform` declaration.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InstanceUniform {
    /// Its name.
    pub name: String,
    /// Its width: 1 for scalars, 2–4 for vectors.
    pub width: u8,
    /// Whether it has `source_color` (values are sRGB, converted to linear).
    pub srgb: bool,
    /// Its default (zero when the declaration gives none), linear.
    pub default: [f32; 4],
}

impl InstanceUniform {
    /// The value it defaults to.
    pub(crate) fn default_value(&self) -> ParamValue {
        value_of(self.width, self.default)
    }

    /// The interchange declaration, standing for the PBR input its name suggests.
    pub(crate) fn parameter(&self) -> IxInstanceParameter {
        IxInstanceParameter {
            name: self.name.clone(),
            default: self.default_value(),
            drives: guess_input(&self.name.to_ascii_lowercase(), self.width),
        }
    }
}

/// Words in a uniform's name that make it a base colour (as the stand-in guesses).
pub(crate) const COLOURISH: [&str; 7] = [
    "albedo", "base", "color", "colour", "tint", "diffuse", "main",
];

/// The PBR input a uniform named `lower` (lower case) `width` wide stands for, if any.
pub(crate) fn guess_input(lower: &str, width: u8) -> Option<IxPbrInput> {
    let colour = width >= 3;
    match () {
        _ if colour && lower.contains("emissi") => Some(IxPbrInput::Emissive),
        _ if colour && COLOURISH.iter().any(|w| lower.contains(w)) => Some(IxPbrInput::BaseColor),
        _ if width == 1 && lower.contains("metal") => Some(IxPbrInput::Metallic),
        _ if width == 1 && lower.contains("rough") => Some(IxPbrInput::Roughness),
        _ => None,
    }
}

/// Every `instance uniform` in `code` whose type has numbers (samplers are left out), in order.
pub(crate) fn instance_uniforms(code: &str) -> Vec<InstanceUniform> {
    let code = without_comments(code);
    let mut out = Vec::new();
    let mut rest = code.as_str();
    while let Some(at) = find_word(rest, "instance") {
        let after = &rest[at + "instance".len()..];
        let (statement, tail) = after.split_once(';').unwrap_or((after, ""));
        if let Some(decl) = statement.trim_start().strip_prefix("uniform")
            && let Some(u) = declaration(decl)
        {
            out.push(u);
        }
        rest = tail;
    }
    out
}

/// `<type> <name> [: hints] [= default]` after `uniform`.
fn declaration(decl: &str) -> Option<InstanceUniform> {
    let (head, default) = match decl.split_once('=') {
        Some((h, d)) => (h, Some(d)),
        None => (decl, None),
    };
    let (head, hints) = head.split_once(':').unwrap_or((head, ""));
    let mut words = head
        .split_whitespace()
        .filter(|w| !matches!(*w, "highp" | "mediump" | "lowp"));
    let width = type_width(words.next()?)?;
    let name = words.next()?.to_owned();
    let srgb = hints.split(',').any(|h| h.trim() == "source_color");
    let raw = default.map_or([0.0; 4], |d| numbers(d, width));
    let default = match srgb {
        true => linear(raw.map(f64::from)),
        false => raw,
    };
    Some(InstanceUniform {
        name,
        width,
        srgb,
        default,
    })
}

/// The width of a GLSL-style scalar or vector type (`None`: not numbers).
fn type_width(ty: &str) -> Option<u8> {
    match ty {
        "float" | "int" | "uint" | "bool" => Some(1),
        _ => {
            let n = ty.strip_prefix(['i', 'u', 'b']).unwrap_or(ty);
            match n {
                "vec2" => Some(2),
                "vec3" => Some(3),
                "vec4" => Some(4),
                _ => None,
            }
        }
    }
}

/// The numbers of a default expression (`vec3(1.0, 0.5, 0)`, `0.5`, `true`), a single one splat.
fn numbers(text: &str, width: u8) -> [f32; 4] {
    let args = text.split_once('(').map_or(text, |(_, a)| a);
    let found: Vec<f32> = args
        .split([',', ')'])
        .map(str::trim)
        .filter_map(|t| match t {
            "true" => Some(1.0),
            "false" => Some(0.0),
            _ => t.trim_end_matches(['f', 'u']).parse::<f32>().ok(),
        })
        .filter(|x| x.is_finite())
        .collect();
    let mut out = [0.0; 4];
    for (i, o) in out.iter_mut().take(usize::from(width)).enumerate() {
        *o = match found.len() {
            1 => found[0],
            _ => found.get(i).copied().unwrap_or(0.0),
        };
    }
    out
}

/// The value of `width` numbers.
fn value_of(width: u8, c: [f32; 4]) -> ParamValue {
    match width {
        1 => ParamValue::Float(c[0]),
        2 => ParamValue::Vec2([c[0], c[1]]),
        3 => ParamValue::Vec3([c[0], c[1], c[2]]),
        _ => ParamValue::Color(c),
    }
}

/// An sRGB colour (alpha linear) as linear.
pub(crate) fn linear(c: [f64; 4]) -> [f32; 4] {
    [
        srgb_to_linear(c[0]) as f32,
        srgb_to_linear(c[1]) as f32,
        srgb_to_linear(c[2]) as f32,
        c[3] as f32,
    ]
}

/// A node's value for `uniform` (or, undeclared, as the value's own type), linear when the
/// uniform is a `source_color`; `None` for a variant without numbers.
pub(crate) fn node_value(
    v: &GodotVariant,
    uniform: Option<&InstanceUniform>,
) -> Option<ParamValue> {
    let width = match uniform {
        Some(u) => u.width,
        None => components(v)?.1,
    };
    param_value(v, width, uniform.is_some_and(|u| u.srgb))
}

/// `v` as a value `width` numbers wide, its colour made linear when `srgb`; `None` for a
/// variant without numbers.
pub(crate) fn param_value(v: &GodotVariant, width: u8, srgb: bool) -> Option<ParamValue> {
    let (raw, _) = components(v)?;
    let c = match srgb {
        true => linear(raw),
        false => raw.map(|x| x as f32),
    };
    Some(value_of(width, c))
}

/// A variant's numbers and its width.
fn components(v: &GodotVariant) -> Option<([f64; 4], u8)> {
    Some(match v {
        GodotVariant::Vector2(a) => ([a[0], a[1], 0.0, 0.0], 2),
        GodotVariant::Vector2i(a) => ([a[0].into(), a[1].into(), 0.0, 0.0], 2),
        GodotVariant::Vector3(a) => ([a[0], a[1], a[2], 0.0], 3),
        GodotVariant::Vector3i(a) => ([a[0].into(), a[1].into(), a[2].into(), 0.0], 3),
        GodotVariant::Vector4(a) | GodotVariant::Color(a) => (*a, 4),
        GodotVariant::Vector4i(a) => (a.map(f64::from), 4),
        GodotVariant::Bool(b) => ([f64::from(u8::from(*b)), 0.0, 0.0, 0.0], 1),
        other => ([number(other)?, 0.0, 0.0, 0.0], 1),
    })
}

/// A node's `instance_shader_parameters/*` values against its materials' `uniforms`; names it
/// can't read are returned for the report.
pub(crate) fn node_params(
    properties: &[(&str, &GodotVariant)],
    uniforms: &[InstanceUniform],
) -> (MaterialParams, Vec<String>) {
    let mut params = MaterialParams::default();
    let mut unread = Vec::new();
    for (name, v) in properties {
        let uniform = uniforms.iter().find(|u| u.name == *name);
        match node_value(v, uniform).filter(|p| p.components().iter().all(|x| x.is_finite())) {
            Some(value) => {
                params.values.insert((*name).to_owned(), value);
            }
            None => unread.push((*name).to_owned()),
        }
    }
    (params, unread)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarations_are_read_past_comments_with_defaults_and_hints() {
        let code = "shader_type spatial;\n// instance uniform float skipped;\n\
                    instance uniform vec4 tint : source_color = vec4(1.0, 0.5, 0.0, 1.0);\n\
                    instance uniform highp float rough = 0.25;\n\
                    instance uniform vec2 offset;\n\
                    uniform float not_per_instance = 1.0;\n\
                    instance uniform sampler2D refused;";
        let found = instance_uniforms(code);
        let names: Vec<&str> = found.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(names, ["tint", "rough", "offset"]);
        assert!(found[0].srgb);
        assert_eq!(found[0].width, 4);
        assert!(
            (found[0].default[1] - 0.214).abs() < 1e-3,
            "sRGB 0.5 is linear 0.214"
        );
        assert_eq!(found[1].default, [0.25, 0.0, 0.0, 0.0]);
        assert_eq!(found[2].default, [0.0; 4]);
    }

    #[test]
    fn names_guess_the_input_they_stand_for() {
        assert_eq!(guess_input("tint", 4), Some(IxPbrInput::BaseColor));
        assert_eq!(guess_input("emission_color", 4), Some(IxPbrInput::Emissive));
        assert_eq!(guess_input("roughness", 1), Some(IxPbrInput::Roughness));
        assert_eq!(guess_input("wobble", 1), None);
        assert_eq!(guess_input("tint", 1), None, "a colour name on a scalar");
    }

    #[test]
    fn node_values_follow_their_uniform() {
        let tint = InstanceUniform {
            name: "tint".into(),
            width: 4,
            srgb: true,
            default: [1.0; 4],
        };
        let red = GodotVariant::Color([1.0, 0.5, 0.0, 1.0]);
        let Some(ParamValue::Color(c)) = node_value(&red, Some(&tint)) else {
            panic!("a colour");
        };
        assert!((c[1] - 0.214).abs() < 1e-3);
        let raw = node_value(&red, None).unwrap();
        assert_eq!(raw, ParamValue::Color([1.0, 0.5, 0.0, 1.0]));
        assert_eq!(
            node_value(&GodotVariant::Int(2), None),
            Some(ParamValue::Float(2.0))
        );
        assert_eq!(node_value(&GodotVariant::String("x".into()), None), None);
    }
}
