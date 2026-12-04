//! Writes variants back as Godot text, in the layout Godot 4.7 saves.

use std::fmt::Write as _;

use base64::Engine as _;

use super::{Format, GodotVariant, ResourceRef, TypeSpec};

/// The Godot text for `value`, writing packed byte arrays as `format` does.
#[must_use]
pub fn emit_variant(value: &GodotVariant, format: Format) -> String {
    let mut out = String::new();
    write_variant(&mut out, value, format);
    out
}

fn write_variant(out: &mut String, value: &GodotVariant, format: Format) {
    use GodotVariant as V;
    match value {
        V::Nil => out.push_str("null"),
        V::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        V::Int(i) => push_display(out, i),
        V::Float(f) => out.push_str(&real(*f, true)),
        V::String(s) => push_quoted(out, s),
        V::StringName(s) => {
            out.push('&');
            push_quoted(out, s);
        }
        V::NodePath(s) => {
            out.push_str("NodePath(");
            push_quoted(out, s);
            out.push(')');
        }
        V::Array(items) => write_array(out, items, format),
        V::TypedArray { element, items } => {
            out.push_str("Array[");
            write_type(out, element);
            out.push_str("](");
            write_array(out, items, format);
            out.push(')');
        }
        V::Dictionary(entries) => write_dictionary(out, entries, format),
        V::TypedDictionary {
            key,
            value,
            entries,
        } => {
            out.push_str("Dictionary[");
            write_type(out, key);
            out.push_str(", ");
            write_type(out, value);
            out.push_str("](");
            write_dictionary(out, entries, format);
            out.push(')');
        }
        V::Object { class, properties } => write_object(out, class, properties, format),
        V::Resource(r) => write_resource(out, r),
        V::PackedByteArray(bytes) => write_bytes(out, bytes, format),
        V::PackedStringArray(items) => {
            out.push_str("PackedStringArray(");
            for (i, s) in items.iter().enumerate() {
                separator(out, i);
                push_quoted(out, s);
            }
            out.push(')');
        }
        other => write_numeric(out, other),
    }
}

/// Math types and numeric packed arrays: `Name(c, c, ...)`.
fn write_numeric(out: &mut String, value: &GodotVariant) {
    use GodotVariant as V;
    let name = value.constructor_name().unwrap_or("Variant");
    let parts: Vec<String> = match value {
        V::Vector2i(c) => ints(c),
        V::Vector3i(c) => ints(c),
        V::Vector4i(c) | V::Rect2i(c) => ints(c),
        V::Vector2(c) => reals(c),
        V::Vector3(c) => reals(c),
        V::Vector4(c) | V::Rect2(c) | V::Plane(c) | V::Quaternion(c) | V::Color(c) => reals(c),
        V::Aabb(c) | V::Transform2D(c) => reals(c),
        V::Basis(c) => reals(c),
        V::Transform3D(c) => reals(c),
        V::Projection(c) => reals(c),
        V::PackedInt32Array(c) => ints(c),
        V::PackedInt64Array(c) => ints(c),
        V::PackedFloat32Array(c) => c.iter().map(|f| real32(*f)).collect(),
        V::PackedFloat64Array(c) => reals(c),
        V::PackedVector2Array(c) => c.iter().flat_map(|v| reals(v)).collect(),
        V::PackedVector3Array(c) => c.iter().flat_map(|v| reals(v)).collect(),
        V::PackedVector4Array(c) | V::PackedColorArray(c) => {
            c.iter().flat_map(|v| reals(v)).collect()
        }
        _ => Vec::new(),
    };
    out.push_str(name);
    out.push('(');
    out.push_str(&parts.join(", "));
    out.push(')');
}

fn ints<T: std::fmt::Display>(values: &[T]) -> Vec<String> {
    values.iter().map(ToString::to_string).collect()
}

fn reals(values: &[f64]) -> Vec<String> {
    values.iter().map(|f| real(*f, false)).collect()
}

fn push_display(out: &mut String, value: impl std::fmt::Display) {
    let _ = write!(out, "{value}");
}

fn separator(out: &mut String, index: usize) {
    if index > 0 {
        out.push_str(", ");
    }
}

fn write_array(out: &mut String, items: &[GodotVariant], format: Format) {
    out.push('[');
    for (i, item) in items.iter().enumerate() {
        separator(out, i);
        write_variant(out, item, format);
    }
    out.push(']');
}

fn write_dictionary(out: &mut String, entries: &[(GodotVariant, GodotVariant)], format: Format) {
    if entries.is_empty() {
        out.push_str("{}");
        return;
    }
    out.push_str("{\n");
    for (i, (k, v)) in entries.iter().enumerate() {
        if i > 0 {
            out.push_str(",\n");
        }
        write_variant(out, k, format);
        out.push_str(": ");
        write_variant(out, v, format);
    }
    out.push_str("\n}");
}

/// `Object(Class,"key":value,...)` and a newline, as Godot writes it.
fn write_object(
    out: &mut String,
    class: &str,
    properties: &[(String, GodotVariant)],
    format: Format,
) {
    out.push_str("Object(");
    out.push_str(class);
    for (key, value) in properties {
        out.push(',');
        push_quoted(out, key);
        out.push(':');
        write_variant(out, value, format);
    }
    out.push_str(")\n");
}

fn write_resource(out: &mut String, r: &ResourceRef) {
    let (name, id) = match r {
        ResourceRef::External(id) => ("ExtResource(", id),
        ResourceRef::Internal(id) => ("SubResource(", id),
    };
    out.push_str(name);
    push_quoted(out, id);
    out.push(')');
}

fn write_type(out: &mut String, spec: &TypeSpec) {
    match spec {
        TypeSpec::Named(name) => out.push_str(name),
        TypeSpec::Script(r) => write_resource(out, r),
    }
}

fn write_bytes(out: &mut String, bytes: &[u8], format: Format) {
    out.push_str("PackedByteArray(");
    match format {
        Format::V4 if !bytes.is_empty() => {
            push_quoted(
                out,
                &base64::engine::general_purpose::STANDARD.encode(bytes),
            );
        }
        Format::V4 => {}
        Format::V3 => out.push_str(&ints(bytes).join(", ")),
    }
    out.push(')');
}

/// A quoted string, escaping `\` and `"` as Godot does (other characters stay raw).
fn push_quoted(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        if matches!(c, '\\' | '"') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
}

/// A float as Godot writes it: shortest round-trip digits; `standalone` floats keep a `.0`.
fn real(f: f64, standalone: bool) -> String {
    special(f).unwrap_or_else(|| layout(&format!("{f:e}"), standalone))
}

fn real32(f: f32) -> String {
    special(f64::from(f)).unwrap_or_else(|| layout(&format!("{f:e}"), false))
}

fn special(f: f64) -> Option<String> {
    if f.is_nan() {
        Some("nan".into())
    } else if f.is_infinite() {
        Some(if f > 0.0 { "inf" } else { "-inf" }.into())
    } else {
        None
    }
}

/// Lays out Rust's shortest `{:e}` text (`-1.5e-7`) positionally or as `1.5e-07`.
fn layout(sci: &str, standalone: bool) -> String {
    let (mantissa, exp) = sci.split_once('e').unwrap_or((sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let (sign, mantissa) = mantissa
        .strip_prefix('-')
        .map_or(("", mantissa), |m| ("-", m));
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    if !(-5..17).contains(&exp) {
        let (head, tail) = digits.split_at(1);
        let dot = if tail.is_empty() { "" } else { "." };
        let exp_sign = if exp < 0 { '-' } else { '+' };
        return format!(
            "{sign}{head}{dot}{tail}e{exp_sign}{:02}",
            exp.unsigned_abs()
        );
    }
    let mut text = positional(&digits, exp);
    if standalone && !text.contains('.') {
        text.push_str(".0");
    }
    format!("{sign}{text}")
}

/// `digits` (d.ddd) times 10^`exp`, written without an exponent.
fn positional(digits: &str, exp: i32) -> String {
    let point = exp + 1;
    if point <= 0 {
        let zeros = "0".repeat(point.unsigned_abs() as usize);
        return format!("0.{zeros}{digits}");
    }
    let point = point.unsigned_abs() as usize;
    if digits.len() <= point {
        format!("{digits}{}", "0".repeat(point - digits.len()))
    } else {
        format!("{}.{}", &digits[..point], &digits[point..])
    }
}
