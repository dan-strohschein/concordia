//! Canonical text omits a field equal to its default (`#[serde(skip_serializing_if = ..)]`).

/// Whether `value` is its type's default (for `skip_serializing_if`).
pub fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// Whether `value` is exactly 1 (for `skip_serializing_if` on a scale that defaults to 1).
pub fn is_one(value: &f32) -> bool {
    *value == 1.0
}
