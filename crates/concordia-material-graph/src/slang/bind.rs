//! Binding a Slang material to its CPU stand-in: one [`ShaderProgram`] whose slots and textures
//! start with the material's parameters (what the Slang reads), followed by the stand-in graph's
//! own, and whose drives are the stand-in's, which must be exactly those the Slang declares.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_graph::{Input, Literal};

use crate::format::ShaderGraph;
use crate::program::{Arg, ArgKind, ShaderProgram};

use super::{ParamValue, SlangModule};

/// A Slang material's GPU part of a [`ShaderProgram`]: its code and where its parameters sit.
#[derive(Debug, Clone, PartialEq)]
pub struct SlangPart {
    /// The project-relative file (named in diagnostics through `#line`).
    pub file: String,
    /// The whole source.
    pub code: String,
    /// The parameters in name order, each with its value and its slot or texture index.
    pub params: Vec<ParamSlot>,
    /// Whether the code changes between frames on a still surface.
    pub per_frame: bool,
}

/// A parameter's place among a program's slots or textures.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamSlot {
    /// Its name (a field of `MaterialParams`).
    pub name: String,
    /// Its value (the kind fixes its Slang type).
    pub value: ParamValue,
    /// Its slot, or its texture index for a texture.
    pub index: usize,
}

impl SlangPart {
    /// A hash of what the GPU code depends on: the source, the file and the parameters' kinds and
    /// places (not their values).
    pub(crate) fn shape(&self) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        h.update(self.file.as_bytes());
        h.update(&[0]);
        h.update(self.code.as_bytes());
        for p in &self.params {
            h.update(format!("|{}:{}:{}", p.name, p.value.kind(), p.index).as_bytes());
        }
        *h.finalize().as_bytes()
    }
}

/// Why a Slang material can't bind to its stand-in or its values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SlangBindError {
    /// The stand-in drives other targets than the Slang declares.
    #[error(
        "the CPU stand-in (the material's `shader` graph) must drive exactly what the Slang declares; \
         missing: [{}], extra: [{}]",
        missing.join(", "),
        extra.join(", ")
    )]
    StandInDrives {
        /// Declared but not driven by the stand-in.
        missing: Vec<String>,
        /// Driven by the stand-in but not declared.
        extra: Vec<String>,
    },
    /// A value names no declared parameter.
    #[error("`{name}` is not a parameter of the Slang material; it has: {known}")]
    UnknownParameter {
        /// The name.
        name: String,
        /// The declared ones.
        known: String,
    },
    /// A value's kind differs from its parameter's.
    #[error("`{name}` is a {expected} parameter, not {found}")]
    ParameterKind {
        /// The parameter.
        name: String,
        /// Its declared kind.
        expected: &'static str,
        /// The value's kind.
        found: &'static str,
    },
    /// A value is not finite.
    #[error("`{name}` must be finite")]
    NotFinite {
        /// The parameter.
        name: String,
    },
}

/// Checks `overrides` against `module`'s declared parameters: known names, the same kinds,
/// finite numbers.
pub fn check_overrides(
    module: &SlangModule,
    overrides: &BTreeMap<String, ParamValue>,
) -> Result<(), SlangBindError> {
    let params = &module.header.parameters;
    for (name, value) in overrides {
        let Some(declared) = params.get(name) else {
            let known = params.keys().cloned().collect::<Vec<_>>().join(", ");
            return Err(SlangBindError::UnknownParameter {
                name: name.clone(),
                known,
            });
        };
        if declared.default.kind() != value.kind() {
            return Err(SlangBindError::ParameterKind {
                name: name.clone(),
                expected: declared.default.kind(),
                found: value.kind(),
            });
        }
        if !value.is_finite() {
            return Err(SlangBindError::NotFinite { name: name.clone() });
        }
    }
    Ok(())
}

impl ShaderProgram {
    /// `self` (a Slang material's compiled stand-in) with the material's GPU code: `module` with
    /// its parameters at `overrides` (else their defaults) in the first slots and textures.
    pub fn with_slang(
        mut self,
        module: &SlangModule,
        overrides: &BTreeMap<String, ParamValue>,
    ) -> Result<Self, SlangBindError> {
        check_overrides(module, overrides)?;
        self.check_drives(module)?;
        let mut params = Vec::new();
        let (mut slots, mut textures) = (Vec::new(), Vec::new());
        for (name, value) in module.values(overrides) {
            let index = match (&value.slot(), &value) {
                (Some(slot), _) => push(&mut slots, *slot),
                (None, ParamValue::Texture(t)) => push(&mut textures, t.clone()),
                (None, _) => continue,
            };
            params.push(ParamSlot { name, value, index });
        }
        self.shift(slots.len(), textures.len());
        slots.append(&mut self.slots);
        textures.append(&mut self.textures);
        (self.slots, self.textures) = (slots, textures);
        self.slang = Some(Arc::new(SlangPart {
            file: module.file.clone(),
            code: module.code.clone(),
            params,
            per_frame: module.per_frame(),
        }));
        Ok(self)
    }

    /// The stand-in's drives must be exactly the declared ones.
    fn check_drives(&self, module: &SlangModule) -> Result<(), SlangBindError> {
        let declared: BTreeSet<&str> = module.header.drives.iter().map(String::as_str).collect();
        let driven: BTreeSet<&str> = self.drives.iter().map(|d| d.target.as_str()).collect();
        if declared == driven {
            return Ok(());
        }
        let list = |a: &BTreeSet<&str>, b: &BTreeSet<&str>| {
            a.difference(b).map(|s| (*s).to_owned()).collect::<Vec<_>>()
        };
        Err(SlangBindError::StandInDrives {
            missing: list(&declared, &driven),
            extra: list(&driven, &declared),
        })
    }

    /// Moves every slot and texture argument past `slots` slots and `textures` textures.
    fn shift(&mut self, slots: usize, textures: usize) {
        let moved = |a: &mut Arg| match &mut a.kind {
            ArgKind::Slot(n) => *n += slots,
            ArgKind::Texture(k) => *k += textures,
            _ => {}
        };
        self.steps
            .iter_mut()
            .flat_map(|s| s.args.iter_mut())
            .for_each(moved);
        self.drives.iter_mut().map(|d| &mut d.arg).for_each(moved);
    }
}

/// Appends `value`; its index.
fn push<T>(list: &mut Vec<T>, value: T) -> usize {
    list.push(value);
    list.len() - 1
}

impl ShaderGraph {
    /// This graph with each `param.*` node named like a parameter of `values` set to its value,
    /// so a Slang material's stand-in follows the material's parameters.
    pub fn with_parameters(&self, values: &BTreeMap<String, ParamValue>) -> Self {
        let mut graph = self.clone();
        for (name, node) in graph.nodes.iter_mut() {
            let Some(value) = values.get(name).filter(|_| node.op.starts_with("param.")) else {
                continue;
            };
            let pin = match value {
                ParamValue::Texture(_) => "texture",
                _ => "value",
            };
            node.inputs
                .insert(pin.to_owned(), Input::Value(literal(value)));
        }
        graph
    }
}

/// A parameter value as a graph literal.
fn literal(value: &ParamValue) -> Literal {
    match value {
        ParamValue::Float(x) => Literal::Float(f64::from(*x)),
        ParamValue::Vec2(v) => Literal::Vec2(*v),
        ParamValue::Vec3(v) => Literal::Vec3(*v),
        ParamValue::Vec4(v) | ParamValue::Color(v) => Literal::Vec4(*v),
        ParamValue::Texture(t) => Literal::Text(t.clone()),
    }
}
