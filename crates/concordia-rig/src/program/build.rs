//! Turning a validated rig into instructions (12.2): units built, outputs given registers,
//! inputs resolved to operands, events ordered.

use std::ops::Range;
use std::sync::Arc;

use serde_json::{Map, Value as Json};

use crate::format::{Input, Rig, Unit, Value};
use crate::program::RigError;
use crate::program::binding::{Binding, unresolved, zero};
use crate::program::frame::{Operand, Register, Source};
use crate::program::schedule::schedule;
use crate::unit::{FieldType, RigUnit, UnitCatalog, instantiate};
use crate::validate::types::{Types, as_input, fields};

/// One unit, built: its implementation and where its operands and output registers are.
pub(crate) struct CompiledUnit {
    pub(crate) name: String,
    pub(crate) imp: Arc<dyn RigUnit>,
    pub(crate) inputs: Range<usize>,
    pub(crate) outputs: Range<usize>,
}

/// A program's parts.
pub(crate) struct Built {
    pub(crate) units: Vec<CompiledUnit>,
    pub(crate) operands: Vec<Operand>,
    pub(crate) outputs: Vec<Register>,
    pub(crate) registers: Vec<Value>,
    pub(crate) events: [Vec<usize>; 3],
}

/// Builds `rig` (validated) against `binding`. Units are indexed in name order, so sorting
/// indices sorts names.
pub(crate) fn build(
    rig: &Rig,
    binding: &Binding,
    catalog: &dyn UnitCatalog,
) -> Result<Built, RigError> {
    let imps = rig
        .units
        .iter()
        .map(|(name, unit)| instantiate(name, unit, binding, catalog))
        .collect::<Result<Vec<_>, _>>()?;
    let mut b = Builder {
        binding,
        names: rig.units.keys().map(String::as_str).collect(),
        types: Types::new(rig, catalog),
        out_ranges: Vec::new(),
        out_names: Vec::new(),
        operands: Vec::new(),
        outputs: Vec::new(),
        registers: Vec::new(),
    };
    for ((name, _), imp) in rig.units.iter().zip(&imps) {
        b.allocate_outputs(name, imp.as_ref());
    }
    let mut units = Vec::with_capacity(imps.len());
    let mut deps = Vec::with_capacity(imps.len());
    for ((name, unit), imp) in rig.units.iter().zip(imps) {
        let (inputs, unit_deps) = b.resolve_inputs(unit, imp.as_ref())?;
        deps.push(unit_deps);
        let outputs = b.out_ranges[units.len()].clone();
        units.push(CompiledUnit {
            name: name.clone(),
            imp,
            inputs,
            outputs,
        });
    }
    let pure: Vec<bool> = units.iter().map(|u| u.imp.descriptor().is_pure()).collect();
    let event = |list: &[String]| -> Result<Vec<usize>, RigError> {
        let listed = list
            .iter()
            .map(|n| b.unit_index(n))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(schedule(&listed, &deps, &pure))
    };
    let events = [
        event(&rig.setup)?,
        event(&rig.forward)?,
        event(&rig.backward)?,
    ];
    Ok(Built {
        units,
        operands: b.operands,
        outputs: b.outputs,
        registers: b.registers,
        events,
    })
}

struct Builder<'a> {
    binding: &'a Binding,
    names: Vec<&'a str>,
    types: Types<'a>,
    out_ranges: Vec<Range<usize>>,
    out_names: Vec<Vec<String>>,
    operands: Vec<Operand>,
    outputs: Vec<Register>,
    registers: Vec<Value>,
}

impl Builder<'_> {
    /// Gives each of `unit`'s outputs a register, starting at the value of its kind that
    /// changes nothing.
    fn allocate_outputs(&mut self, unit: &str, imp: &dyn RigUnit) {
        let start = self.outputs.len();
        let mut names = Vec::new();
        for output in &imp.descriptor().outputs {
            names.push(output.name.clone());
            let kind = self.types.output_kind(unit, &output.name);
            self.outputs.push(Register(self.registers.len() as u32));
            self.registers.push(kind.map_or(Value::F32(0.0), zero));
        }
        self.out_ranges.push(start..self.outputs.len());
        self.out_names.push(names);
    }

    /// `unit`'s pin fields as operands, in descriptor order, and the units they read (sorted).
    fn resolve_inputs(
        &mut self,
        unit: &Unit,
        imp: &dyn RigUnit,
    ) -> Result<(Range<usize>, Vec<usize>), RigError> {
        let values: Map<String, Json> = fields(unit);
        let start = self.operands.len();
        let mut deps = Vec::new();
        for input in &imp.descriptor().inputs {
            if !matches!(input.ty, FieldType::Pin { .. }) {
                continue;
            }
            let source = match values.get(&input.name).and_then(as_input) {
                None => Source::Absent,
                Some(given) => self.source(&given, &mut deps)?,
            };
            self.operands.push(Operand(source));
        }
        deps.sort_unstable();
        deps.dedup();
        Ok((start..self.operands.len(), deps))
    }

    fn source(&self, input: &Input, deps: &mut Vec<usize>) -> Result<Source, RigError> {
        Ok(match input {
            Input::Lit(v) => Source::Lit(*v),
            Input::Param(p) => Source::Param(
                self.binding
                    .param(p)
                    .ok_or_else(|| unresolved("parameter", p))?,
            ),
            Input::Control(c) => Source::Control(
                self.binding
                    .control(c)
                    .ok_or_else(|| unresolved("control", c))?,
            ),
            Input::Bone(b) => Source::Bone(self.binding.bone(b)?),
            Input::Out(unit, output) => {
                let u = self.unit_index(unit)?;
                deps.push(u);
                Source::Reg(self.register(u, unit, output)?)
            }
        })
    }

    fn register(&self, u: usize, unit: &str, output: &str) -> Result<usize, RigError> {
        let at = self.out_names[u]
            .iter()
            .position(|o| o == output)
            .ok_or_else(|| unresolved("output", &format!("{unit}.{output}")))?;
        Ok(self.outputs[self.out_ranges[u].start + at].0 as usize)
    }

    fn unit_index(&self, name: &str) -> Result<usize, RigError> {
        self.names
            .binary_search(&name)
            .map_err(|_| unresolved("unit", name))
    }
}
