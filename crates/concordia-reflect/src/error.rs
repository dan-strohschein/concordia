//! Errors from dynamic (de)serialization and hashing.

/// A reflected value could not be built, serialized or hashed.
///
/// `pointer` fields are RFC 6901 JSON Pointers into the input (`""` is the root).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ReflectError {
    /// No type is registered under `name`.
    #[error("no type named {name:?} is registered")]
    UnknownType {
        /// The requested name.
        name: String,
    },
    /// A value has the wrong JSON type.
    #[error("at {pointer:?}: expected {expected}, found {found}")]
    Invalid {
        /// Where.
        pointer: String,
        /// What the schema wants.
        expected: String,
        /// What was given.
        found: String,
    },
    /// A required field is absent.
    #[error("at {pointer:?}: missing required field {field:?}")]
    MissingField {
        /// The containing object.
        pointer: String,
        /// The missing field.
        field: String,
    },
    /// An object has a field the type does not define.
    #[error("at {pointer:?}: unknown field {field:?}; expected one of {expected:?}")]
    UnknownField {
        /// The containing object.
        pointer: String,
        /// The extra field.
        field: String,
        /// The fields the type defines.
        expected: Vec<&'static str>,
    },
    /// A number is outside its declared range.
    #[error("at {pointer:?}: {value} is outside the range [{min}, {max}]")]
    OutOfRange {
        /// Where.
        pointer: String,
        /// The value given.
        value: f64,
        /// Lower bound.
        min: f64,
        /// Upper bound.
        max: f64,
    },
    /// serde rejected a value that passed shape validation.
    #[error("cannot deserialize {type_name}: {message}")]
    Deserialize {
        /// The target type.
        type_name: String,
        /// serde's message.
        message: String,
    },
    /// The type's own validation refused a value that has its shape (ADR-0548).
    #[error("invalid {type_name}: {message}")]
    Rejected {
        /// The type.
        type_name: String,
        /// Its validation's message, naming the field.
        message: String,
    },
    /// A value could not be serialized.
    #[error("cannot serialize {type_name}: {message}")]
    Serialize {
        /// The source type.
        type_name: String,
        /// serde's message.
        message: String,
    },
}

impl ReflectError {
    /// A JSON Pointer to the offending value (an unknown or missing field's own path; `""` for
    /// errors with no position).
    pub fn path(&self) -> String {
        match self {
            Self::UnknownField { pointer, field, .. } | Self::MissingField { pointer, field } => {
                crate::validate::child(pointer, field)
            }
            Self::Invalid { pointer, .. } | Self::OutOfRange { pointer, .. } => pointer.clone(),
            _ => String::new(),
        }
    }

    /// What is wrong, in one line, without the position.
    pub fn problem(&self) -> String {
        match self {
            Self::UnknownField { field, .. } => format!("unknown field `{field}`"),
            Self::MissingField { field, .. } => format!("missing field `{field}`"),
            Self::OutOfRange {
                value, min, max, ..
            } => {
                format!("{value} is outside [{min}, {max}]")
            }
            Self::Invalid {
                expected, found, ..
            } => format!("expected {expected}, found {found}"),
            other => other.to_string(),
        }
    }

    /// How to fix it, when there is a likely fix: the nearest field name, the field to add, or
    /// the allowed range.
    pub fn fix(&self) -> Option<String> {
        match self {
            Self::UnknownField {
                field, expected, ..
            } => Some(
                match concordia_core::suggest::did_you_mean(field, expected.iter().copied()).first()
                {
                    Some(best) => format!("did you mean `{best}`?"),
                    None => {
                        let mut sorted = expected.clone();
                        sorted.sort_unstable();
                        format!("expected one of {}", sorted.join(", "))
                    }
                },
            ),
            Self::MissingField { field, .. } => Some(format!("add `{field}: ..`")),
            Self::OutOfRange { min, max, .. } => Some(format!("use a value from {min} to {max}")),
            _ => None,
        }
    }
}
