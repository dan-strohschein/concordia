//! The shading language's types, as far as lowering needs them: scalars, vectors, square
//! matrices, samplers, structs and arrays, with their Slang spelling.

use crate::shader::ast::Type;

/// A scalar kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scalar {
    /// `bool`.
    Bool,
    /// `int`.
    Int,
    /// `uint`.
    Uint,
    /// `float`.
    Float,
}

impl Scalar {
    fn slang(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::Int => "int",
            Self::Uint => "uint",
            Self::Float => "float",
        }
    }
}

/// A sampler's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamplerKind {
    /// `sampler2D` (also `isampler2D`/`usampler2D`).
    Tex2D,
    /// `sampler2DArray` (also integer): a texture array packed as one 2D texture (M21 21.40).
    Array2D,
    /// `sampler3D` (also integer): a volume packed as square slices in one 2D texture (M21
    /// 21.59; Unreal's pseudo volume texture), read through the texture array's layout.
    Volume3D,
    /// Cube and external samplers: no engine equivalent.
    Other,
}

/// A type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ty {
    /// `void`.
    Void,
    /// A scalar.
    Scalar(Scalar),
    /// A vector of 2–4 scalars.
    Vector(Scalar, u8),
    /// A square float matrix of size 2–4 (columns as Godot sees them).
    Matrix(u8),
    /// A sampler.
    Sampler(SamplerKind),
    /// A struct, by name.
    Struct(String),
    /// An array of `len` elements (`None`: sized by its initializer).
    Array(Box<Ty>, Option<usize>),
    /// Not known (an unresolved name): lowering keeps going without type-directed rewrites.
    Unknown,
}

impl Ty {
    /// `float`.
    pub const FLOAT: Self = Self::Scalar(Scalar::Float);
    /// `int`.
    pub const INT: Self = Self::Scalar(Scalar::Int);
    /// `bool`.
    pub const BOOL: Self = Self::Scalar(Scalar::Bool);

    /// A float vector of width `n` (a float when 1).
    pub fn vec(n: u8) -> Self {
        match n {
            1 => Self::FLOAT,
            n => Self::Vector(Scalar::Float, n),
        }
    }

    /// A built-in or struct type by its shading-language name (no array).
    pub fn named(name: &str) -> Self {
        let vector = |s: Scalar, rest: &str| match rest.parse::<u8>() {
            Ok(n @ 2..=4) => Self::Vector(s, n),
            _ => Self::Unknown,
        };
        match name {
            "void" => Self::Void,
            "bool" => Self::BOOL,
            "int" => Self::INT,
            "uint" => Self::Scalar(Scalar::Uint),
            "float" => Self::FLOAT,
            "mat2" | "mat2x2" => Self::Matrix(2),
            "mat3" | "mat3x3" => Self::Matrix(3),
            "mat4" | "mat4x4" => Self::Matrix(4),
            "sampler2D" | "isampler2D" | "usampler2D" => Self::Sampler(SamplerKind::Tex2D),
            "sampler2DArray" | "isampler2DArray" | "usampler2DArray" => {
                Self::Sampler(SamplerKind::Array2D)
            }
            "sampler3D" | "isampler3D" | "usampler3D" => Self::Sampler(SamplerKind::Volume3D),
            n if n.starts_with("sampler")
                || n.starts_with("isampler")
                || n.starts_with("usampler") =>
            {
                Self::Sampler(SamplerKind::Other)
            }
            n => {
                if let Some(r) = n.strip_prefix("bvec") {
                    vector(Scalar::Bool, r)
                } else if let Some(r) = n.strip_prefix("ivec") {
                    vector(Scalar::Int, r)
                } else if let Some(r) = n.strip_prefix("uvec") {
                    vector(Scalar::Uint, r)
                } else if let Some(r) = n.strip_prefix("vec") {
                    vector(Scalar::Float, r)
                } else {
                    Self::Struct(n.to_owned())
                }
            }
        }
    }

    /// The type of a declaration (`len`: the array size when known).
    pub fn of(ty: &Type, len: Option<usize>) -> Self {
        let base = Self::named(&ty.name);
        match &ty.array {
            None => base,
            Some(_) => Self::Array(Box::new(base), len),
        }
    }

    /// The Slang spelling of the element type (arrays are spelled at the name).
    pub fn slang(&self) -> String {
        match self {
            Self::Void => "void".to_owned(),
            Self::Scalar(s) => s.slang().to_owned(),
            Self::Vector(s, n) => format!("{}{n}", s.slang()),
            Self::Matrix(n) => format!("float{n}x{n}"),
            Self::Sampler(_) => "uint".to_owned(),
            Self::Struct(name) => name.clone(),
            Self::Array(inner, _) => inner.slang(),
            Self::Unknown => "float".to_owned(),
        }
    }

    /// The `[n]` suffix of an array declaration (empty otherwise).
    pub fn array_suffix(&self) -> String {
        match self {
            Self::Array(_, Some(n)) => format!("[{n}]"),
            Self::Array(_, None) => "[]".to_owned(),
            _ => String::new(),
        }
    }

    /// The scalar kind of a scalar or vector.
    pub fn scalar(&self) -> Option<Scalar> {
        match self {
            Self::Scalar(s) | Self::Vector(s, _) => Some(*s),
            Self::Matrix(_) => Some(Scalar::Float),
            _ => None,
        }
    }

    /// The component count of a scalar (1) or vector.
    pub fn width(&self) -> Option<u8> {
        match self {
            Self::Scalar(_) => Some(1),
            Self::Vector(_, n) => Some(*n),
            _ => None,
        }
    }

    /// The same shape with scalar kind `s`.
    pub fn with_scalar(&self, s: Scalar) -> Self {
        match self {
            Self::Vector(_, n) => Self::Vector(s, *n),
            _ => Self::Scalar(s),
        }
    }

    /// The type of `x[i]`.
    pub fn element(&self) -> Self {
        match self {
            Self::Array(inner, _) => (**inner).clone(),
            Self::Matrix(n) => Self::vec(*n),
            Self::Vector(s, _) => Self::Scalar(*s),
            _ => Self::Unknown,
        }
    }

    /// The value an uninitialized local starts with (Slang needs one; Godot leaves it
    /// undefined).
    pub fn zero_init(&self) -> String {
        match self {
            Self::Array(..) | Self::Struct(_) => "{}".to_owned(),
            t => t.zero(),
        }
    }

    /// The zero (or neutral) value of the type, in Slang.
    pub fn zero(&self) -> String {
        match self {
            Self::Scalar(Scalar::Bool) => "false".to_owned(),
            Self::Scalar(Scalar::Int) => "0".to_owned(),
            Self::Scalar(Scalar::Uint) => "0u".to_owned(),
            Self::Scalar(Scalar::Float) | Self::Unknown => "0.0".to_owned(),
            Self::Vector(Scalar::Bool, n) => format!("bool{n}(false)"),
            Self::Vector(..) | Self::Matrix(_) => format!("{}(0)", self.slang()),
            _ => format!("({}){{}}", self.slang()),
        }
    }
}

/// The type of `a op b` for an arithmetic operator.
pub fn arithmetic(a: &Ty, b: &Ty) -> Ty {
    match (a, b) {
        (Ty::Matrix(n), Ty::Vector(..)) | (Ty::Vector(..), Ty::Matrix(n)) => Ty::vec(*n),
        (Ty::Matrix(n), _) | (_, Ty::Matrix(n)) => Ty::Matrix(*n),
        (Ty::Vector(..), _) => a.clone(),
        (_, Ty::Vector(..)) => b.clone(),
        (Ty::Unknown, _) => b.clone(),
        _ => a.clone(),
    }
}

/// The type a swizzle of `base` with `fields` reads (`None`: not a swizzle).
pub fn swizzle(base: &Ty, fields: &str) -> Option<Ty> {
    let (s, n) = match base {
        Ty::Vector(s, n) => (*s, *n),
        Ty::Scalar(s) => (*s, 1),
        _ => return None,
    };
    let sets = ["xyzw", "rgba", "stpq"];
    let set = sets
        .iter()
        .find(|set| fields.chars().all(|c| set.contains(c)))?;
    let fits = fields
        .chars()
        .all(|c| set.find(c).is_some_and(|i| i < usize::from(n)));
    let len = u8::try_from(fields.len()).ok()?;
    let ty = match len {
        1 => Ty::Scalar(s),
        n => Ty::Vector(s, n),
    };
    (fits && (1..=4).contains(&len)).then_some(ty)
}

/// A swizzle spelled with `xyzw` (Slang has no `stpq`; `rgba` is spelled alike for one form).
pub fn swizzle_xyzw(fields: &str) -> String {
    fields
        .chars()
        .map(|c| match c {
            's' | 'r' => 'x',
            't' | 'g' => 'y',
            'p' | 'b' => 'z',
            'q' | 'a' => 'w',
            c => c,
        })
        .collect()
}
