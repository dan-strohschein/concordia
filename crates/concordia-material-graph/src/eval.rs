//! The CPU evaluator: a compiled program run at one surface point. It is the oracle the GPU's
//! generated code must match.

use crate::program::{Arg, ArgKind, ShaderProgram};
use crate::spec::{Cx, Fallback};
use crate::value::Value;

/// A surface point, as the shader sees it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ShaderIn {
    /// First UV set.
    pub uv0: [f32; 2],
    /// Second UV set (the first when the mesh has one).
    pub uv1: [f32; 2],
    /// World position.
    pub world: [f32; 3],
    /// Object-space position.
    pub object: [f32; 3],
    /// World normal (unit length).
    pub normal: [f32; 3],
    /// Object-space normal.
    pub object_normal: [f32; 3],
    /// Unit direction from the surface toward the camera.
    pub view: [f32; 3],
    /// Camera position.
    pub camera: [f32; 3],
    /// Seconds since the world started.
    pub time: f32,
    /// A stable random number per object, 0..1.
    pub random: f32,
}

/// One driven input's value: `target` (`<node>.<field>`) and its components.
#[derive(Debug, Clone, PartialEq)]
pub struct Driven {
    /// `<node>.<field>`.
    pub target: String,
    /// The value, at the target's width (a scalar splats; a colour without alpha gets alpha 1).
    pub value: Value,
}

impl ShaderProgram {
    /// Runs the program at `input`; `sample(k, uv)` reads texture `k` of [`Self::textures`].
    pub fn eval(
        &self,
        input: &ShaderIn,
        sample: &dyn Fn(usize, [f32; 2]) -> [f32; 4],
    ) -> Vec<Driven> {
        let mut results: Vec<Value> = Vec::with_capacity(self.steps().len());
        for step in self.steps() {
            let args: Vec<Value> = step
                .args
                .iter()
                .map(|a| self.read(a, &results, input))
                .collect();
            let cx = Cx {
                input,
                generic: step.generic,
                width: step.width,
                sample,
            };
            results.push((step.op.eval)(&cx, &args));
        }
        self.drives()
            .iter()
            .map(|d| {
                let v = self.read(&d.arg, &results, input);
                let mut value = Value::build(d.width, |i| v.at(i));
                if d.width == 4 && v.width == 3 {
                    value.c[3] = 1.0;
                }
                Driven {
                    target: d.target.clone(),
                    value,
                }
            })
            .collect()
    }

    fn read(&self, arg: &Arg, results: &[Value], input: &ShaderIn) -> Value {
        let width = arg.width.max(1);
        match arg.kind {
            ArgKind::Step { step, sel } => sel.read(&results[step]),
            ArgKind::Slot(n) => Value::of(self.slots()[n], width),
            ArgKind::Const(c) => Value::of(c, width),
            ArgKind::Texture(n) => Value::scalar(n as f32),
            ArgKind::Input(f) => fallback_value(f, input),
        }
    }
}

/// A surface-point fallback's value.
fn fallback_value(f: Fallback, i: &ShaderIn) -> Value {
    let v3 = |v: [f32; 3]| Value::of([v[0], v[1], v[2], 0.0], 3);
    match f {
        Fallback::Uv0 => Value::of([i.uv0[0], i.uv0[1], 0.0, 0.0], 2),
        Fallback::World => v3(i.world),
        Fallback::Normal => v3(i.normal),
        Fallback::Time => Value::scalar(i.time),
        Fallback::Const(c) => Value::of(c, 4),
        Fallback::Required => Value::scalar(0.0),
    }
}
