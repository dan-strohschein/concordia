//! Typed reads of attribute and property values, with spanned errors.

use crate::res_path::ResPath;
use crate::text::{GodotVariant, ParseError, ParseErrorKind, Property, PropertyList};
use crate::uid::Uid;

/// A `WrongType` error for `property`.
pub(crate) fn wrong_type(property: &Property, expected: &'static str) -> ParseError {
    ParseError::new(
        ParseErrorKind::WrongType {
            name: property.key.clone(),
            expected,
            found: property.value.type_name(),
        },
        property.span,
    )
}

/// Reads `key` with `read`, or `None` when it is absent.
fn read<T>(
    props: &[Property],
    key: &str,
    expected: &'static str,
    read: impl FnOnce(&GodotVariant) -> Option<T>,
) -> Result<Option<T>, ParseError> {
    props
        .entry(key)
        .map(|p| read(&p.value).ok_or_else(|| wrong_type(p, expected)))
        .transpose()
}

/// A string (or StringName) value.
pub(crate) fn string(props: &[Property], key: &str) -> Result<Option<String>, ParseError> {
    read(props, key, "a string", |v| v.as_str().map(str::to_owned))
}

/// An integer value.
pub(crate) fn int(props: &[Property], key: &str) -> Result<Option<i64>, ParseError> {
    read(props, key, "an integer", GodotVariant::as_int)
}

/// A float value (integers widen).
pub(crate) fn float(props: &[Property], key: &str) -> Result<Option<f64>, ParseError> {
    read(props, key, "a number", GodotVariant::as_float)
}

/// A bool value.
pub(crate) fn boolean(props: &[Property], key: &str) -> Result<Option<bool>, ParseError> {
    read(props, key, "a bool", GodotVariant::as_bool)
}

/// A `Vector3` value.
pub(crate) fn vector3(props: &[Property], key: &str) -> Result<Option<[f64; 3]>, ParseError> {
    read(props, key, "a Vector3", |v| match v {
        GodotVariant::Vector3(c) => Some(*c),
        _ => None,
    })
}

/// A `res://` path value.
pub(crate) fn res_path(props: &[Property], key: &str) -> Result<Option<ResPath>, ParseError> {
    let Some(p) = props.entry(key) else {
        return Ok(None);
    };
    let text = p
        .value
        .as_str()
        .ok_or_else(|| wrong_type(p, "a res:// path"))?;
    ResPath::new(text)
        .map(Some)
        .map_err(|kind| ParseError::new(kind, p.span))
}

/// A `uid://` value; Godot's `uid://<invalid>` reads as absent.
pub(crate) fn uid(props: &[Property], key: &str) -> Result<Option<Uid>, ParseError> {
    let Some(p) = props.entry(key) else {
        return Ok(None);
    };
    let text = p
        .value
        .as_str()
        .ok_or_else(|| wrong_type(p, "a uid:// string"))?;
    Uid::parse(text).map_err(|kind| ParseError::new(kind, p.span))
}

/// A required value: `MissingAttribute` on the section when absent.
pub(crate) fn required<T>(
    value: Option<T>,
    section: &crate::text::Tag,
    attribute: &'static str,
) -> Result<T, ParseError> {
    value.ok_or_else(|| {
        ParseError::new(
            ParseErrorKind::MissingAttribute {
                section: section.name.clone(),
                attribute,
            },
            section.span,
        )
    })
}

/// The properties whose keys are not in `known`, in order.
pub(crate) fn extra(props: &[Property], known: &[&str]) -> Vec<Property> {
    props
        .iter()
        .filter(|p| !known.contains(&p.key.as_str()))
        .cloned()
        .collect()
}
