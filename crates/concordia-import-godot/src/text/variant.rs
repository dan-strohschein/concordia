//! `GodotVariant`: every literal a Godot 4 text resource can hold.

/// A Godot `Variant` literal as written in tscn, tres, `project.godot` and `.import` files.
#[derive(Debug, Clone, PartialEq)]
pub enum GodotVariant {
    /// `null`.
    Nil,
    /// `true` or `false`.
    Bool(bool),
    /// A 64-bit integer.
    Int(i64),
    /// A 64-bit float, including `inf`, `-inf` and `nan`.
    Float(f64),
    /// A quoted string.
    String(String),
    /// `&"name"`.
    StringName(String),
    /// `NodePath("A/B:property")`.
    NodePath(String),
    /// `Vector2(x, y)`.
    Vector2([f64; 2]),
    /// `Vector2i(x, y)`.
    Vector2i([i32; 2]),
    /// `Vector3(x, y, z)`.
    Vector3([f64; 3]),
    /// `Vector3i(x, y, z)`.
    Vector3i([i32; 3]),
    /// `Vector4(x, y, z, w)`.
    Vector4([f64; 4]),
    /// `Vector4i(x, y, z, w)`.
    Vector4i([i32; 4]),
    /// `Rect2(x, y, width, height)`.
    Rect2([f64; 4]),
    /// `Rect2i(x, y, width, height)`.
    Rect2i([i32; 4]),
    /// `Plane(a, b, c, d)`.
    Plane([f64; 4]),
    /// `Quaternion(x, y, z, w)`.
    Quaternion([f64; 4]),
    /// `AABB(x, y, z, size_x, size_y, size_z)`.
    Aabb([f64; 6]),
    /// `Basis(...)`: the x, y and z columns, row by row as Godot writes them.
    Basis([f64; 9]),
    /// `Transform2D(...)`: x axis, y axis, origin.
    Transform2D([f64; 6]),
    /// `Transform3D(...)`: the basis (nine values) then the origin.
    Transform3D([f64; 12]),
    /// `Projection(...)`: four columns of four.
    Projection([f64; 16]),
    /// `Color(r, g, b, a)`.
    Color([f64; 4]),
    /// `RID()`: never serializable, always empty.
    Rid,
    /// `Callable()`: never serializable, always empty.
    Callable,
    /// `Signal()`: never serializable, always empty.
    Signal,
    /// `[a, b, ...]`.
    Array(Vec<GodotVariant>),
    /// `Array[T]([a, b, ...])`.
    TypedArray {
        /// The element type.
        element: TypeSpec,
        /// The elements.
        items: Vec<GodotVariant>,
    },
    /// `{ key: value, ... }`, in source order.
    Dictionary(Vec<(GodotVariant, GodotVariant)>),
    /// `Dictionary[K, V]({ ... })`.
    TypedDictionary {
        /// The key type.
        key: TypeSpec,
        /// The value type.
        value: TypeSpec,
        /// The entries, in source order.
        entries: Vec<(GodotVariant, GodotVariant)>,
    },
    /// `Object(Class, "property": value, ...)`, as `project.godot` writes input events.
    Object {
        /// The Godot class name.
        class: String,
        /// The properties, in source order.
        properties: Vec<(String, GodotVariant)>,
    },
    /// `ExtResource("id")` or `SubResource("id")`.
    Resource(ResourceRef),
    /// `PackedByteArray(...)`: inline in format 3, base64 in format 4.
    PackedByteArray(Vec<u8>),
    /// `PackedInt32Array(...)`.
    PackedInt32Array(Vec<i32>),
    /// `PackedInt64Array(...)`.
    PackedInt64Array(Vec<i64>),
    /// `PackedFloat32Array(...)`.
    PackedFloat32Array(Vec<f32>),
    /// `PackedFloat64Array(...)`.
    PackedFloat64Array(Vec<f64>),
    /// `PackedStringArray(...)`.
    PackedStringArray(Vec<String>),
    /// `PackedVector2Array(...)`.
    PackedVector2Array(Vec<[f64; 2]>),
    /// `PackedVector3Array(...)`.
    PackedVector3Array(Vec<[f64; 3]>),
    /// `PackedVector4Array(...)`.
    PackedVector4Array(Vec<[f64; 4]>),
    /// `PackedColorArray(...)`.
    PackedColorArray(Vec<[f64; 4]>),
}

/// A reference to a resource declared in the same file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ResourceRef {
    /// `ExtResource("id")`: an `[ext_resource]` of this file.
    External(String),
    /// `SubResource("id")`: a `[sub_resource]` of this file.
    Internal(String),
}

/// The element, key or value type of a typed array or dictionary.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeSpec {
    /// A built-in or class name, e.g. `int`, `Color`, `Node`.
    Named(String),
    /// A script type, e.g. `ExtResource("2_abc")`.
    Script(ResourceRef),
}

impl GodotVariant {
    /// The string of a `String` or `StringName`.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) | Self::StringName(s) => Some(s),
            _ => None,
        }
    }

    /// The value of an `Int`.
    #[must_use]
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(i) => Some(*i),
            _ => None,
        }
    }

    /// The value of a `Float`, or of an `Int` widened.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn as_float(&self) -> Option<f64> {
        match self {
            Self::Float(f) => Some(*f),
            Self::Int(i) => Some(*i as f64),
            _ => None,
        }
    }

    /// The value of a `Bool`.
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The items of an `Array` or `TypedArray`.
    #[must_use]
    pub fn as_array(&self) -> Option<&[GodotVariant]> {
        match self {
            Self::Array(items) | Self::TypedArray { items, .. } => Some(items),
            _ => None,
        }
    }

    /// The entries of a `Dictionary` or `TypedDictionary`.
    #[must_use]
    pub fn as_dictionary(&self) -> Option<&[(GodotVariant, GodotVariant)]> {
        match self {
            Self::Dictionary(entries) | Self::TypedDictionary { entries, .. } => Some(entries),
            _ => None,
        }
    }

    /// The reference of an `ExtResource` or `SubResource`.
    #[must_use]
    pub fn as_resource(&self) -> Option<&ResourceRef> {
        match self {
            Self::Resource(r) => Some(r),
            _ => None,
        }
    }

    /// The value under a string key of a dictionary, or a property of an `Object`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&GodotVariant> {
        match self {
            Self::Object { properties, .. } => properties
                .iter()
                .rev()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v),
            _ => self
                .as_dictionary()?
                .iter()
                .rev()
                .find(|(k, _)| k.as_str() == Some(key))
                .map(|(_, v)| v),
        }
    }

    /// The Godot type name, as `typeof` would name it.
    #[must_use]
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Nil => "Nil",
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::Float(_) => "float",
            Self::String(_) => "String",
            Self::StringName(_) => "StringName",
            Self::NodePath(_) => "NodePath",
            Self::Object { .. } | Self::Resource(_) => "Object",
            Self::Array(_) | Self::TypedArray { .. } => "Array",
            Self::Dictionary(_) | Self::TypedDictionary { .. } => "Dictionary",
            other => other.constructor_name().unwrap_or("Variant"),
        }
    }

    /// The constructor name of a math or packed-array literal.
    pub(crate) fn constructor_name(&self) -> Option<&'static str> {
        Some(match self {
            Self::Vector2(_) => "Vector2",
            Self::Vector2i(_) => "Vector2i",
            Self::Vector3(_) => "Vector3",
            Self::Vector3i(_) => "Vector3i",
            Self::Vector4(_) => "Vector4",
            Self::Vector4i(_) => "Vector4i",
            Self::Rect2(_) => "Rect2",
            Self::Rect2i(_) => "Rect2i",
            Self::Plane(_) => "Plane",
            Self::Quaternion(_) => "Quaternion",
            Self::Aabb(_) => "AABB",
            Self::Basis(_) => "Basis",
            Self::Transform2D(_) => "Transform2D",
            Self::Transform3D(_) => "Transform3D",
            Self::Projection(_) => "Projection",
            Self::Color(_) => "Color",
            Self::Rid => "RID",
            Self::Callable => "Callable",
            Self::Signal => "Signal",
            Self::PackedByteArray(_) => "PackedByteArray",
            Self::PackedInt32Array(_) => "PackedInt32Array",
            Self::PackedInt64Array(_) => "PackedInt64Array",
            Self::PackedFloat32Array(_) => "PackedFloat32Array",
            Self::PackedFloat64Array(_) => "PackedFloat64Array",
            Self::PackedStringArray(_) => "PackedStringArray",
            Self::PackedVector2Array(_) => "PackedVector2Array",
            Self::PackedVector3Array(_) => "PackedVector3Array",
            Self::PackedVector4Array(_) => "PackedVector4Array",
            Self::PackedColorArray(_) => "PackedColorArray",
            _ => return None,
        })
    }

    /// Calls `visit` on this value and every value nested inside it, depth first.
    pub fn visit(&self, visit: &mut impl FnMut(&GodotVariant)) {
        visit(self);
        match self {
            Self::Array(items) | Self::TypedArray { items, .. } => {
                items.iter().for_each(|v| v.visit(visit));
            }
            Self::Dictionary(entries) | Self::TypedDictionary { entries, .. } => {
                for (k, v) in entries {
                    k.visit(visit);
                    v.visit(visit);
                }
            }
            Self::Object { properties, .. } => properties.iter().for_each(|(_, v)| v.visit(visit)),
            _ => {}
        }
    }
}

impl std::fmt::Display for ResourceRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::External(id) => write!(f, "ExtResource({id:?})"),
            Self::Internal(id) => write!(f, "SubResource({id:?})"),
        }
    }
}
