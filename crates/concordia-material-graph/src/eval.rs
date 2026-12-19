//! The CPU evaluator: a compiled program run at one surface point. It is the oracle the GPU's
//! generated code must match.

use crate::instance::INSTANCE_ROWS;
use crate::program::{Arg, ArgKind, ShaderProgram};
use crate::spec::{Cx, Fallback};
use crate::stage::clamp_length;
use crate::value::Value;

/// A surface point, as the shader sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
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
    /// The drawn instance's block (M21 21.10): its custom data, then its per-instance
    /// parameters ([`ShaderProgram::instance_block`]; zero when it reads none).
    pub instance: [[f32; 4]; INSTANCE_ROWS],
    /// The mesh's vertex colour, linear RGBA (white for a mesh without one; M21 21.13).
    pub color: [f32; 4],
    /// Object to world, as columns (the drawn instance's world matrix).
    pub model: [[f32; 4]; 4],
    /// Object normals to world normals (the inverse transpose of `model`'s 3×3), as columns.
    pub model_normal: [[f32; 3]; 3],
    /// World to view (the camera's view matrix), as columns.
    pub view_matrix: [[f32; 4]; 4],
    /// View to world (the camera's world matrix without scale), as columns.
    pub inv_view_matrix: [[f32; 4]; 4],
    /// View to clip (the camera's projection, reverse-Z), as columns.
    pub projection: [[f32; 4]; 4],
    /// Clip to view, as columns.
    pub inv_projection: [[f32; 4]; 4],
    /// The viewport's size in pixels.
    pub viewport: [f32; 2],
    /// The pixel's position in the viewport, from its top left (pixel centres at .5; M21 21.15).
    pub pixel: [f32; 2],
    /// The sky's or fog volume's own inputs (M21 21.17; [`crate::SkyIn`], [`crate::FogIn`]).
    pub domain: [[f32; 4]; crate::DOMAIN_ROWS],
    /// The light being applied, in the light stage only (M21 21.16; zero elsewhere).
    pub light: ShaderLight,
}

/// One light at a surface point, as a material's light function reads it (M21 21.16): Godot's
/// `light()` inputs (`li` on the GPU).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ShaderLight {
    /// Unit direction toward the light.
    pub direction: [f32; 3],
    /// Colour × intensity reaching a surface facing the light, before attenuation.
    pub color: [f32; 3],
    /// Distance (inverse square included), cone and shadow attenuation.
    pub attenuation: f32,
    /// 1 for a directional light, else 0.
    pub directional: f32,
    /// The slab's shading normal (unit length).
    pub normal: [f32; 3],
    /// The slab's base colour.
    pub albedo: [f32; 3],
    /// The slab's roughness.
    pub roughness: f32,
    /// The slab's metallic.
    pub metallic: f32,
    /// The slab's dielectric specular amount.
    pub specular: f32,
}

/// The 4×4 identity, as columns.
pub const IDENTITY4: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// The 3×3 identity, as columns.
pub const IDENTITY3: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

impl Default for ShaderIn {
    /// A point at the origin of a mesh without vertex colours (white), every matrix the identity
    /// and a 1×1 viewport whose centre is the pixel.
    fn default() -> Self {
        Self {
            uv0: [0.0; 2],
            uv1: [0.0; 2],
            world: [0.0; 3],
            object: [0.0; 3],
            normal: [0.0; 3],
            object_normal: [0.0; 3],
            view: [0.0; 3],
            camera: [0.0; 3],
            time: 0.0,
            random: 0.0,
            instance: [[0.0; 4]; INSTANCE_ROWS],
            color: [1.0; 4],
            model: IDENTITY4,
            model_normal: IDENTITY3,
            view_matrix: IDENTITY4,
            inv_view_matrix: IDENTITY4,
            projection: IDENTITY4,
            inv_projection: IDENTITY4,
            viewport: [1.0; 2],
            pixel: [0.5; 2],
            light: ShaderLight::default(),
            domain: [[0.0; 4]; crate::DOMAIN_ROWS],
        }
    }
}

/// One driven input's value: `target` (`<node>.<field>`) and its components.
#[derive(Debug, Clone, PartialEq)]
pub struct Driven {
    /// `<node>.<field>`.
    pub target: String,
    /// The value, at the target's width (a scalar splats; a colour without alpha gets alpha 1).
    pub value: Value,
}

/// What a pixel reads of the scene already drawn behind it (M21 21.15, ADR-0441): Unreal's
/// SceneColor and SceneDepth. Screen points are UVs from the viewport's top left.
pub trait SceneSource {
    /// The lit opaque scene's colour at `uv`, linear and exposed (as the HDR target holds it).
    fn color(&self, uv: [f32; 2]) -> [f32; 3];
    /// The opaque scene's device depth at `uv` (reverse-Z: 0 is the far plane, or nothing).
    fn depth(&self, uv: [f32; 2]) -> f32;
}

/// No scene to read (shadow passes, the vertex stage, opaque draws): black, at the far plane.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoScene;

impl SceneSource for NoScene {
    fn color(&self, _: [f32; 2]) -> [f32; 3] {
        [0.0; 3]
    }

    fn depth(&self, _: [f32; 2]) -> f32 {
        0.0
    }
}

/// A texture reader: texture `k` at a UV.
type Sampler<'a> = dyn Fn(usize, [f32; 2]) -> [f32; 4] + 'a;

impl ShaderProgram {
    /// Runs the program at `input`; `sample(k, uv)` reads texture `k` of [`Self::textures`].
    /// Scene reads see [`NoScene`].
    pub fn eval(
        &self,
        input: &ShaderIn,
        sample: &dyn Fn(usize, [f32; 2]) -> [f32; 4],
    ) -> Vec<Driven> {
        self.eval_in(input, sample, &NoScene)
    }

    /// [`Self::eval`] with scene reads from `scene` (M21 21.15).
    pub fn eval_in(
        &self,
        input: &ShaderIn,
        sample: &dyn Fn(usize, [f32; 2]) -> [f32; 4],
        scene: &dyn SceneSource,
    ) -> Vec<Driven> {
        let results = self.run(input, (sample, scene), &vec![true; self.steps().len()]);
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

    /// The light function at `input` (its `light` set): `light.diffuse` and `light.specular`, zero
    /// where undriven (`None` without either; M21 21.16). Only the steps they reach run.
    pub fn eval_light(
        &self,
        input: &ShaderIn,
        sample: &dyn Fn(usize, [f32; 2]) -> [f32; 4],
    ) -> Option<[[f32; 3]; 2]> {
        let drives = self.light_drives();
        if drives.iter().all(Option::is_none) {
            return None;
        }
        let args = drives.iter().flatten().map(|&d| self.drives()[d].arg);
        let results = self.run(input, (sample, &NoScene), &self.reached(args));
        Some(drives.map(|d| {
            d.map_or([0.0; 3], |d| {
                let v = self.read(&self.drives()[d].arg, &results, input);
                [v.at(0), v.at(1), v.at(2)]
            })
        }))
    }

    /// The World Position Offset at vertex `input`, its length clamped to `bound` as the GPU's
    /// `shader_wpo` does (`None` without a vertex-stage drive; M21 21.13).
    pub fn eval_offset(&self, input: &ShaderIn, bound: f32) -> Option<[f32; 3]> {
        let d = &self.drives()[self.vertex_drive()?];
        let no_texture = |_: usize, _: [f32; 2]| [1.0; 4];
        let results = self.run(input, (&no_texture, &NoScene), &self.reached([d.arg]));
        let v = self.read(&d.arg, &results, input);
        Some(clamp_length([v.at(0), v.at(1), v.at(2)], bound.max(0.0)))
    }

    /// The Pixel Depth Offset at pixel `input`, held at 0 or more as the GPU's depth write does
    /// (`None` without the drive; M21 21.71).
    pub fn eval_depth_offset(
        &self,
        input: &ShaderIn,
        sample: &dyn Fn(usize, [f32; 2]) -> [f32; 4],
    ) -> Option<f32> {
        let d = &self.drives()[self.depth_drive()?];
        let results = self.run(input, (sample, &NoScene), &self.reached([d.arg]));
        Some(self.read(&d.arg, &results, input).at(0).max(0.0))
    }

    /// Every step marked in `reached`, in order (the rest read as zero).
    fn run(
        &self,
        input: &ShaderIn,
        (sample, scene): (&Sampler<'_>, &dyn SceneSource),
        reached: &[bool],
    ) -> Vec<Value> {
        let mut results: Vec<Value> = Vec::with_capacity(self.steps().len());
        for (i, step) in self.steps().iter().enumerate() {
            if !reached.get(i).copied().unwrap_or(false) {
                results.push(Value::splat(0.0, step.width.max(1)));
                continue;
            }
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
                scene,
            };
            results.push((step.op.eval)(&cx, &args));
        }
        results
    }

    fn read(&self, arg: &Arg, results: &[Value], input: &ShaderIn) -> Value {
        let width = arg.width.max(1);
        match arg.kind {
            ArgKind::Step { step, sel } => sel.read(&results[step]),
            ArgKind::Slot(n) => Value::of(self.slots()[n], width),
            ArgKind::Const(c) => Value::of(c, width),
            ArgKind::Texture(n) => Value::scalar(n as f32),
            ArgKind::Input(f) => fallback_value(f, input),
            ArgKind::Instance(n) => {
                Value::of(input.instance.get(n).copied().unwrap_or_default(), width)
            }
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
        Fallback::ScreenUv => v2(screen_uv(i)),
        Fallback::Const(c) => Value::of(c, 4),
        Fallback::Required => Value::scalar(0.0),
    }
}

/// The pixel's screen UV: its position over the viewport's size (0 where the size is 0).
pub(crate) fn screen_uv(i: &ShaderIn) -> [f32; 2] {
    let d = |a: f32, b: f32| if b == 0.0 { 0.0 } else { a / b };
    [d(i.pixel[0], i.viewport[0]), d(i.pixel[1], i.viewport[1])]
}

/// A 2-wide value.
pub(crate) fn v2(v: [f32; 2]) -> Value {
    Value::of([v[0], v[1], 0.0, 0.0], 2)
}
