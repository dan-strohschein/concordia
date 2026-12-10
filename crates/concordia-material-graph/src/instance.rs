//! Per-instance data (M21 21.10, ADR-0440 point 3): what a program reads per drawn instance
//! rather than per material. An instance's block is row [`INSTANCE_CUSTOM_ROW`], the custom data
//! (Godot's `INSTANCE_CUSTOM`, Unreal's Per-Instance Custom Data), then one row per per-instance
//! parameter (Godot's `instance uniform`) in the order the program declares them. A program that
//! reads none has no block, and its code is exactly what it was before per-instance data.

use crate::program::ShaderProgram;

/// The most per-instance parameters one material declares (Godot allows as many per shader).
pub const MAX_INSTANCE_PARAMS: usize = 16;

/// Rows of the largest per-instance block: the custom data and every parameter.
pub const INSTANCE_ROWS: usize = 1 + MAX_INSTANCE_PARAMS;

/// The block row holding the instance's custom data (`input.instance_custom`).
pub const INSTANCE_CUSTOM_ROW: usize = 0;

/// The op family declaring per-instance parameters (`instance.float` and the rest).
pub const INSTANCE_FAMILY: &str = "instance";

/// The op reading the instance's custom data.
pub const INSTANCE_CUSTOM_OP: &str = "input.instance_custom";

/// A per-instance parameter a program declares: an `instance.*` node a drive reaches.
#[derive(Debug, Clone, PartialEq)]
pub struct InstanceParam {
    /// The node's name, which instances override it by.
    pub name: String,
    /// Its width (1–4; 4 for a colour).
    pub width: u8,
    /// The value an instance that doesn't override it reads (unused components zero).
    pub default: [f32; 4],
    /// Its row in the instance's block.
    pub row: usize,
}

impl ShaderProgram {
    /// Whether the program reads per-instance data (custom data or a per-instance parameter).
    pub fn reads_instance(&self) -> bool {
        !self.instance_params().is_empty()
            || self.steps().iter().any(|s| s.op.op == INSTANCE_CUSTOM_OP)
    }

    /// The per-instance parameter `name`, if the program declares it.
    pub fn instance_param(&self, name: &str) -> Option<&InstanceParam> {
        self.instance_params().iter().find(|p| p.name == name)
    }

    /// Rows of each instance's block (0 when the program reads no per-instance data).
    pub fn instance_rows(&self) -> usize {
        match self.reads_instance() {
            true => 1 + self.instance_params().len(),
            false => 0,
        }
    }

    /// An instance's block: `custom`, then each parameter's override from `value` (given the
    /// parameter) or its default. Empty when the program reads no per-instance data.
    pub fn instance_block(
        &self,
        custom: [f32; 4],
        value: &dyn Fn(&InstanceParam) -> Option<[f32; 4]>,
    ) -> Vec<[f32; 4]> {
        if !self.reads_instance() {
            return Vec::new();
        }
        let mut block = Vec::with_capacity(self.instance_rows());
        block.push(finite(custom));
        block.extend(
            self.instance_params()
                .iter()
                .map(|p| value(p).map_or(p.default, |v| narrowed(finite(v), p.width))),
        );
        block
    }
}

/// `block` as a shader input's fixed rows (rows past [`INSTANCE_ROWS`] are dropped; missing ones
/// are zero).
pub fn instance_rows_of(block: &[[f32; 4]]) -> [[f32; 4]; INSTANCE_ROWS] {
    let mut rows = [[0.0; 4]; INSTANCE_ROWS];
    rows.iter_mut().zip(block).for_each(|(r, b)| *r = *b);
    rows
}

/// `v` with non-finite components zeroed (shaders never see NaN from data).
fn finite(v: [f32; 4]) -> [f32; 4] {
    v.map(|x| if x.is_finite() { x } else { 0.0 })
}

/// `v` with the components past `width` zeroed, as a slot holds them.
fn narrowed(mut v: [f32; 4], width: u8) -> [f32; 4] {
    v.iter_mut().skip(usize::from(width)).for_each(|x| *x = 0.0);
    v
}
