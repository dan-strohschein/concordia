//! Attribute layouts: which particle attributes an emitter allocates and where each lives in GPU memory.
//!
//! An emitter's pool is structure-of-arrays: one region per attribute, each `capacity` elements at
//! the attribute's GPU stride. Built-ins come first in [`Builtin::ALL`] order, then custom
//! attributes by name. A region starts at its element's alignment (`float3`/`float4` 16 bytes,
//! `float2` 8, scalars 4) and the pool's size rounds up to 16 bytes: exactly how Slang lays out a
//! struct of arrays (`SparxPool`, below) on MSL and SPIR-V (std430), which is how
//! `layout_matches_slang_reflection` checks it. `Float3` takes 16 bytes per element, as `float3`
//! does in Slang's structured buffers.
//!
//! Instances of one definition share a buffer; instance `n` owns the whole pool at
//! [`AttributeLayout::instance_offset`]`(n)`, so slices never overlap and growing the buffer by
//! whole pools never moves a live instance (open question 14).
//!
//! ```
//! use std::collections::BTreeMap;
//! use concordia_sparx::layout::AttributeLayout;
//! let layout = AttributeLayout::new(64, &BTreeMap::new(), &[]).expect("valid");
//! assert_eq!(layout.bytes_per_particle(), 16 + 16 + 4 + 4 + 4);
//! assert!(layout.slang_declarations().contains("struct SparxPool"));
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use concordia_core::suggest::did_you_mean;

use crate::format::AttrType;
use crate::validate::{DiagnosticKind, VfxDiagnostic};

/// A built-in particle attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Builtin {
    /// `Float3`, always present.
    Position,
    /// `Float3`, always present.
    Velocity,
    /// `F32` seconds since spawn, always present.
    Age,
    /// `F32` seconds the particle lives, always present.
    Lifetime,
    /// `U32` stable particle id, always present.
    Id,
    /// `Float4`, optional.
    Color,
    /// `Float2`, optional.
    Size,
    /// `F32` radians, optional.
    Rotation,
    /// `F32`, optional.
    Mass,
    /// `U32`, optional.
    RibbonId,
    /// `U32`, optional.
    SpawnIndex,
}

impl Builtin {
    /// Every built-in in layout order; the first [`Builtin::ALWAYS`] are always present.
    pub const ALL: [Builtin; 11] = [
        Self::Position,
        Self::Velocity,
        Self::Age,
        Self::Lifetime,
        Self::Id,
        Self::Color,
        Self::Size,
        Self::Rotation,
        Self::Mass,
        Self::RibbonId,
        Self::SpawnIndex,
    ];

    /// How many of [`Builtin::ALL`] (from the start) are always present.
    pub const ALWAYS: usize = 5;

    /// The attribute's name in modules, renderers and generated Slang.
    pub fn name(self) -> &'static str {
        match self {
            Self::Position => "position",
            Self::Velocity => "velocity",
            Self::Age => "age",
            Self::Lifetime => "lifetime",
            Self::Id => "id",
            Self::Color => "color",
            Self::Size => "size",
            Self::Rotation => "rotation",
            Self::Mass => "mass",
            Self::RibbonId => "ribbon_id",
            Self::SpawnIndex => "spawn_index",
        }
    }

    /// Its type.
    pub fn ty(self) -> AttrType {
        match self {
            Self::Position | Self::Velocity => AttrType::Float3,
            Self::Age | Self::Lifetime | Self::Rotation | Self::Mass => AttrType::F32,
            Self::Id | Self::RibbonId | Self::SpawnIndex => AttrType::U32,
            Self::Color => AttrType::Float4,
            Self::Size => AttrType::Float2,
        }
    }

    /// Whether every emitter has it, used or not.
    pub fn always_present(self) -> bool {
        Self::ALL[..Self::ALWAYS].contains(&self)
    }

    /// The built-in with this name.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.name() == name)
    }
}

/// How one user (a module in a stage, a renderer, a data interface) touches attributes, by name.
///
/// 11.3's module descriptors and the renderers produce these; the layout only needs the sets.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AttributeUse {
    /// Attributes it reads.
    pub reads: BTreeSet<String>,
    /// Attributes it writes.
    pub writes: BTreeSet<String>,
    /// Attributes it declares a default for (a read of them needs no writer).
    pub defaults: BTreeSet<String>,
}

/// The bytes one element of `ty` takes in a GPU array.
pub fn gpu_stride(ty: AttrType) -> u32 {
    match ty {
        AttrType::F32 | AttrType::U32 | AttrType::I32 => 4,
        AttrType::Float2 => 8,
        AttrType::Float3 | AttrType::Float4 => 16,
    }
}

/// The alignment of an array of `ty` (its region's start).
pub fn gpu_alignment(ty: AttrType) -> u32 {
    gpu_stride(ty)
}

/// The Slang spelling of `ty`.
pub fn slang_type(ty: AttrType) -> &'static str {
    match ty {
        AttrType::F32 => "float",
        AttrType::Float2 => "float2",
        AttrType::Float3 => "float3",
        AttrType::Float4 => "float4",
        AttrType::U32 => "uint",
        AttrType::I32 => "int",
    }
}

/// One attribute's region in the pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttributeRegion {
    /// Attribute name.
    pub name: String,
    /// Its type.
    pub ty: AttrType,
    /// The built-in it is, if any.
    pub builtin: Option<Builtin>,
    /// Byte offset of element 0 from the instance's pool start.
    pub offset: u64,
    /// Bytes per element.
    pub stride: u32,
    /// Bytes of the region (`capacity * stride`).
    pub size: u64,
}

impl AttributeRegion {
    /// The region's required start alignment in bytes.
    pub fn alignment(&self) -> u32 {
        gpu_alignment(self.ty)
    }
}

/// The attributes an emitter allocates and their regions, in layout order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttributeLayout {
    capacity: u32,
    regions: Vec<AttributeRegion>,
    pool_bytes: u64,
}

/// Pool sizes round up to this (the struct alignment Slang gives `SparxPool`).
const POOL_ALIGN: u64 = 16;

fn align(value: u64, to: u64) -> u64 {
    value.div_ceil(to) * to
}

impl AttributeLayout {
    /// The layout for an emitter of `capacity` with `custom` attributes, given every user's `uses`.
    ///
    /// Always-present built-ins are allocated regardless; others only if some use reads or writes
    /// them. Errors (paths `/attributes/<name>`, relative to the emitter): an attribute that is
    /// neither built in nor declared, a custom name that shadows a built-in, and a read with no
    /// writer and no declared default (always-present built-ins are written by the simulation).
    pub fn new(
        capacity: u32,
        custom: &BTreeMap<String, AttrType>,
        uses: &[AttributeUse],
    ) -> Result<Self, Vec<VfxDiagnostic>> {
        let mut errors = Vec::new();
        let diagnostic = |name: &str, message: String, suggestion: Option<String>| VfxDiagnostic {
            kind: DiagnosticKind::Schema,
            path: format!("/attributes/{name}"),
            message,
            suggestion,
            compile: None,
        };
        for name in custom.keys() {
            if Builtin::from_name(name).is_some() {
                errors.push(diagnostic(
                    name,
                    format!("`{name}` is a built-in attribute"),
                    Some(format!("rename it or use the built-in `{name}`")),
                ));
            }
        }
        let union = |pick: fn(&AttributeUse) -> &BTreeSet<String>| -> BTreeSet<&str> {
            uses.iter()
                .flat_map(|u| pick(u).iter().map(String::as_str))
                .collect()
        };
        let reads = union(|u| &u.reads);
        let writes = union(|u| &u.writes);
        let defaults = union(|u| &u.defaults);
        let known = Builtin::ALL
            .iter()
            .map(|b| b.name())
            .chain(custom.keys().map(String::as_str));
        let used: BTreeSet<&str> = reads.union(&writes).copied().collect();
        for name in used.iter().chain(defaults.difference(&used)) {
            if Builtin::from_name(name).is_none() && !custom.contains_key(*name) {
                let suggestion = match did_you_mean(name, known.clone()).first() {
                    Some(best) => format!("did you mean `{best}`?"),
                    None => format!("declare `{name}` under `attributes`"),
                };
                errors.push(diagnostic(
                    name,
                    format!("no attribute is named `{name}`"),
                    Some(suggestion),
                ));
            }
        }
        for name in &reads {
            let always = Builtin::from_name(name).is_some_and(Builtin::always_present);
            let known = Builtin::from_name(name).is_some() || custom.contains_key(*name);
            if known && !always && !writes.contains(name) && !defaults.contains(name) {
                errors.push(diagnostic(
                    name,
                    format!("`{name}` is read but never written"),
                    Some(format!(
                        "add a module that writes `{name}`, or declare a default for it"
                    )),
                ));
            }
        }
        if !errors.is_empty() {
            errors.sort_by(|a, b| a.path.cmp(&b.path));
            return Err(errors);
        }
        let mut wanted: Vec<(String, AttrType, Option<Builtin>)> = Builtin::ALL
            .into_iter()
            .filter(|b| {
                b.always_present() || used.contains(b.name()) || defaults.contains(b.name())
            })
            .map(|b| (b.name().to_owned(), b.ty(), Some(b)))
            .collect();
        wanted.extend(
            custom
                .iter()
                .filter(|(n, _)| used.contains(n.as_str()) || defaults.contains(n.as_str()))
                .map(|(n, t)| (n.clone(), *t, None)),
        );
        let mut end = 0u64;
        let regions = wanted
            .into_iter()
            .map(|(name, ty, builtin)| {
                let stride = gpu_stride(ty);
                let offset = align(end, u64::from(gpu_alignment(ty)));
                let size = u64::from(capacity) * u64::from(stride);
                end = offset + size;
                AttributeRegion {
                    name,
                    ty,
                    builtin,
                    offset,
                    stride,
                    size,
                }
            })
            .collect();
        Ok(Self {
            capacity,
            regions,
            pool_bytes: align(end, POOL_ALIGN),
        })
    }

    /// Slots per instance.
    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    /// The allocated attributes in layout order.
    pub fn regions(&self) -> &[AttributeRegion] {
        &self.regions
    }

    /// The region of `name`, if allocated.
    pub fn region(&self, name: &str) -> Option<&AttributeRegion> {
        self.regions.iter().find(|r| r.name == name)
    }

    /// GPU bytes per particle slot (the sum of strides; what `vfx.validate` reports).
    pub fn bytes_per_particle(&self) -> u32 {
        self.regions.iter().map(|r| r.stride).sum()
    }

    /// Bytes of one instance's pool (every region, padded to 16).
    pub fn pool_bytes(&self) -> u64 {
        self.pool_bytes
    }

    /// Where instance `n`'s pool starts in the definition's shared buffer.
    pub fn instance_offset(&self, n: u32) -> u64 {
        u64::from(n) * self.pool_bytes
    }

    /// The Slang declarations 11.4's kernels include.
    ///
    /// Constants for capacity, pool size and each region's offset and stride; `sparx_load_<name>` and
    /// `sparx_store_<name>(buffer, instance, slot, …)` over a `RWByteAddressBuffer`; and
    /// `struct SparxPool`, the same layout as a struct of arrays (one instance's pool).
    pub fn slang_declarations(&self) -> String {
        let mut out =
            String::from("// Generated by concordia-sparx: the emitter's attribute layout.\n");
        let _ = writeln!(out, "static const uint SPARX_CAPACITY = {};", self.capacity);
        let _ = writeln!(
            out,
            "static const uint SPARX_POOL_BYTES = {};",
            self.pool_bytes
        );
        for r in &self.regions {
            let upper = r.name.to_ascii_uppercase();
            let _ = writeln!(
                out,
                "static const uint SPARX_{upper}_OFFSET = {};",
                r.offset
            );
            let _ = writeln!(
                out,
                "static const uint SPARX_{upper}_STRIDE = {};",
                r.stride
            );
        }
        out.push_str("\nstruct SparxPool {\n");
        for r in &self.regions {
            let _ = writeln!(
                out,
                "    {} {}[{}];",
                slang_type(r.ty),
                r.name,
                self.capacity
            );
        }
        out.push_str("};\n");
        for r in &self.regions {
            let (name, ty) = (&r.name, slang_type(r.ty));
            let upper = name.to_ascii_uppercase();
            let (load, words) = match r.ty {
                AttrType::F32 | AttrType::U32 | AttrType::I32 => ("Load", ""),
                AttrType::Float2 => ("Load2", "2"),
                AttrType::Float3 => ("Load3", "3"),
                AttrType::Float4 => ("Load4", "4"),
            };
            let (from_bits, to_bits) = match r.ty {
                AttrType::U32 => ("", ""),
                AttrType::I32 => ("asint", "asuint"),
                _ => ("asfloat", "asuint"),
            };
            let _ = write!(
                out,
                "\nuint sparx_{name}_address(uint instance, uint slot) {{ return instance * SPARX_POOL_BYTES + SPARX_{upper}_OFFSET + slot * SPARX_{upper}_STRIDE; }}\n\
                 {ty} sparx_load_{name}(RWByteAddressBuffer b, uint instance, uint slot) {{ return {from_bits}(b.{load}(sparx_{name}_address(instance, slot))); }}\n\
                 void sparx_store_{name}(RWByteAddressBuffer b, uint instance, uint slot, {ty} v) {{ b.Store{words}(sparx_{name}_address(instance, slot), {to_bits}(v)); }}\n"
            );
        }
        out
    }
}
