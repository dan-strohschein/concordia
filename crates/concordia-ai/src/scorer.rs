//! Scores from Function graphs (M23a 23a.5): a pure graph with one f32 output, whose inputs are
//! blackboard keys of the same name.

use std::collections::BTreeMap;

use concordia_graph::ir::{Function, Scalar};
use concordia_graph::{Graph, NodeLibrary, compile_function};

use crate::{BbType, BbValue, Blackboard};

/// An input's type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ty {
    Bool,
    I32,
    I64,
    F32,
    Vec3,
}

impl Ty {
    fn parse(ty: &str) -> Option<Self> {
        Some(match ty {
            "bool" => Self::Bool,
            "i32" => Self::I32,
            "i64" => Self::I64,
            "f32" => Self::F32,
            "Vec3" => Self::Vec3,
            _ => return None,
        })
    }

    /// Whether a key of type `key` can fill it.
    fn takes(self, key: BbType) -> bool {
        matches!(
            (self, key),
            (Self::Bool, BbType::Bool)
                | (Self::I32 | Self::I64, BbType::Int)
                | (Self::F32, BbType::Float | BbType::Int)
                | (Self::Vec3, BbType::Vec3)
        )
    }
}

/// A compiled scoring graph.
#[derive(Debug, Clone)]
pub struct Scorer {
    inputs: Vec<(String, Ty)>,
    function: Function,
}

impl Scorer {
    /// Checks and compiles `graph`.
    pub fn new(graph: &Graph, lib: &NodeLibrary) -> Result<Self, String> {
        let outputs: Vec<&str> = graph
            .signature
            .outputs
            .iter()
            .map(|o| o.ty.as_str())
            .collect();
        if outputs != ["f32"] {
            return Err(format!(
                "a scoring graph has one f32 output, not {outputs:?}"
            ));
        }
        let input = |p: &concordia_graph::PinDecl| match Ty::parse(&p.ty) {
            Some(ty) => Ok((p.name.clone(), ty)),
            None => Err(format!(
                "input `{}` is a {}; a scoring graph takes bool, i32, i64, f32 and Vec3",
                p.name, p.ty
            )),
        };
        let inputs = graph
            .signature
            .inputs
            .iter()
            .map(input)
            .collect::<Result<_, _>>()?;
        let compiled = compile_function(graph, lib).map_err(|d| crate::loading::lines(&d))?;
        Ok(Self {
            inputs,
            function: compiled.ir,
        })
    }

    /// Whether a tree's `keys` fill every input.
    pub fn fits(&self, keys: &BTreeMap<String, BbType>) -> Result<(), String> {
        for (name, ty) in &self.inputs {
            match keys.get(name) {
                Some(key) if ty.takes(*key) => {}
                Some(key) => return Err(format!("input `{name}` can't take a {key:?} key")),
                None => return Err(format!("input `{name}` is no key of the tree")),
            }
        }
        Ok(())
    }

    /// Its output (unset keys are 0; an output that is no number is 0).
    pub fn score(&self, bb: &Blackboard) -> f32 {
        let mut args = Vec::with_capacity(self.inputs.len());
        for (name, ty) in &self.inputs {
            let value = bb.get(name);
            let int = match value {
                Some(BbValue::Int(i)) => *i,
                _ => 0,
            };
            match ty {
                Ty::Bool => {
                    args.push(Scalar::I32(i32::from(value == Some(&BbValue::Bool(true)))));
                }
                Ty::I32 => args.push(Scalar::I32(
                    int.clamp(i32::MIN.into(), i32::MAX.into()) as i32
                )),
                Ty::I64 => args.push(Scalar::I64(int)),
                Ty::F32 => args.push(Scalar::F32(value.and_then(BbValue::number).unwrap_or(0.0))),
                Ty::Vec3 => {
                    let v = match value {
                        Some(BbValue::Vec3(v)) => *v,
                        _ => [0.0; 3],
                    };
                    args.extend(v.map(Scalar::F32));
                }
            }
        }
        match self.function.eval(&args).as_deref() {
            Ok([Scalar::F32(v)]) if v.is_finite() => *v,
            _ => 0.0,
        }
    }
}
