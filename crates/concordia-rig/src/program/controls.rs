//! `Controls`: every control value of one program, each in its own space (12.5): what
//! `RigProgram::backward` gives and `RigProgram::forward` takes.

use std::sync::Arc;

use crate::format::Value;
use crate::program::RigError;
use crate::program::binding::Binding;
use crate::program::frame::refused;
use crate::program::values::admit;

/// One program's control values, by slot, each in the control's own space.
#[derive(Debug, Clone)]
pub struct Controls {
    binding: Arc<Binding>,
    values: Vec<Value>,
}

impl Controls {
    /// `values` (one per control, already admitted) for `binding`.
    pub(crate) fn new(binding: Arc<Binding>, values: Vec<Value>) -> Self {
        debug_assert_eq!(values.len(), binding.controls.len());
        Self { binding, values }
    }

    /// Whether these are `binding`'s controls.
    pub(crate) fn belongs_to(&self, binding: &Arc<Binding>) -> bool {
        Arc::ptr_eq(&self.binding, binding)
    }

    /// The values, by slot.
    pub(crate) fn values(&self) -> &[Value] {
        &self.values
    }

    /// Control `name`'s value.
    pub fn get(&self, name: &str) -> Option<Value> {
        self.binding.control(name).map(|c| self.values[c])
    }

    /// Sets control `name` (in its own space): of its kind, finite, rotations of non-zero
    /// length (normalized); clamped to its limits.
    pub fn set(&mut self, name: &str, value: Value) -> Result<(), RigError> {
        let c = self
            .binding
            .control(name)
            .ok_or_else(|| RigError::UnknownControl {
                name: name.to_owned(),
            })?;
        let spec = &self.binding.controls[c];
        let stored = admit(spec.kind, spec.limits.as_ref(), value)
            .map_err(|r| refused(r, format!("control {name:?}"), spec.kind, &value))?;
        self.values[c] = stored;
        Ok(())
    }

    /// Every control, by name (sorted), with its value.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Value)> {
        self.binding
            .controls
            .iter()
            .zip(&self.values)
            .map(|(spec, v)| (spec.name.as_str(), *v))
    }

    /// How many controls there are.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether the rig has no controls.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}
