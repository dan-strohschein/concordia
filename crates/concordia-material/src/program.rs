//! Materials compiled into postfix closure programs: each `Slab` op is one closure, and the
//! operators combine results on a small stack. The GPU interprets the same program.

use concordia_assets::{
    AssetRef, Material, MaterialError, MaterialNode, Slab, TextureUv, Triplanar,
};
use concordia_core::math::Vec3;
use concordia_material_graph::{
    Driven, FOG_DENSITY, NoScene, SceneSource, ShaderIn, ShaderProgram, Stage,
};

use crate::bsdf::{eval_slab, eval_slab_scaled, slab_transmittance};
use crate::light::{LightInputs, LightSample, custom_light};

/// One instruction of a material program.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// Push slab `index` (a closure).
    Slab(usize),
    /// Pop bottom then top; push top layered over bottom.
    Vertical,
    /// Pop b then a; push their mix (`mix` of the surface is b).
    Horizontal {
        /// Fraction that is b.
        mix: f32,
        /// Per-pixel mix (R), multiplied by `mix` on the GPU.
        mix_texture: Option<AssetRef>,
        /// The UV set and transform `mix_texture` is read with.
        mix_uv: TextureUv,
    },
    /// Pop x; push x covering `coverage` of the surface.
    Coverage {
        /// Covered fraction.
        coverage: f32,
    },
}

/// A material ready to evaluate: its slabs (with node names) and postfix ops.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialProgram {
    slabs: Vec<(String, Slab)>,
    ops: Vec<Op>,
    /// The node each op comes from.
    op_nodes: Vec<String>,
    blend: bool,
    shader: Option<ShaderProgram>,
    /// The shader graph's textures, in its order (`ShaderProgram::textures`).
    shader_textures: Vec<AssetRef>,
    /// The World Position Offset bound, when the graph drives the offset (M21 21.13).
    displacement: Option<f32>,
    /// How the bound follows each instance (M21 21.84).
    scaling: concordia_material_graph::OffsetScaling,
}

/// A program with its shader graph's drives applied at one point (ADR-0386).
#[derive(Debug, Clone, PartialEq)]
pub struct DrivenPoint {
    /// The program with driven factors in place.
    pub program: MaterialProgram,
    /// A driven tangent-space normal per slab (replacing its normal map).
    pub normals: Vec<Option<[f32; 3]>>,
    /// A driven occlusion per slab (multiplying its occlusion texture's).
    pub occlusion: Vec<Option<f32>>,
}

/// A texture as a slot reads it: the texture, the slot's UV settings and its slab's projection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextureSlot<'a> {
    /// The texture.
    pub texture: &'a AssetRef,
    /// The slot's UV set and transform.
    pub uv: TextureUv,
    /// The slab's triplanar projection, if any (never for a mix texture).
    pub triplanar: Option<Triplanar>,
}

/// The result of shading one point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shaded {
    /// Reflected light per unit incoming radiance (BSDF × N·L); premultiplied when blending.
    pub color: Vec3,
    /// Emitted light toward the viewer (premultiplied when blending).
    pub emissive: Vec3,
    /// Coverage of the surface (for masking and blending).
    pub alpha: f32,
}

impl MaterialProgram {
    /// Validates and compiles `material`.
    pub fn compile(material: &Material) -> Result<Self, MaterialError> {
        material.validate()?;
        let mut program = Self {
            slabs: Vec::new(),
            ops: Vec::new(),
            op_nodes: Vec::new(),
            blend: material.alpha_mode.scales_by_alpha(),
            shader: material.shader_program()?,
            shader_textures: Vec::new(),
            displacement: material.displacement(),
            scaling: material.offset_scaling(),
        };
        // Validated: every shader texture is an asset reference.
        program.shader_textures = program
            .shader
            .iter()
            .flat_map(|s| s.textures())
            .filter_map(|t| t.parse().ok())
            .collect();
        program.emit(material, &material.root);
        Ok(program)
    }

    /// Appends the postfix ops of `name` (the material is validated, so names resolve).
    fn emit(&mut self, material: &Material, name: &str) {
        let Some(node) = material.node(name) else {
            debug_assert!(false, "validated materials resolve every name");
            return;
        };
        let op = match node {
            MaterialNode::Slab(slab) => {
                self.slabs.push((name.to_owned(), slab.clone()));
                Op::Slab(self.slabs.len() - 1)
            }
            MaterialNode::Vertical { top, bottom } => {
                self.emit(material, top);
                self.emit(material, bottom);
                Op::Vertical
            }
            MaterialNode::Horizontal {
                a,
                b,
                mix,
                mix_texture,
                mix_uv,
            } => {
                self.emit(material, a);
                self.emit(material, b);
                Op::Horizontal {
                    mix: *mix,
                    mix_texture: mix_texture.clone(),
                    mix_uv: *mix_uv,
                }
            }
            MaterialNode::Coverage { node, coverage } => {
                self.emit(material, node);
                Op::Coverage {
                    coverage: *coverage,
                }
            }
        };
        self.ops.push(op);
        self.op_nodes.push(name.to_owned());
    }

    /// The node each op comes from, in op order.
    pub fn op_nodes(&self) -> &[String] {
        &self.op_nodes
    }

    /// The compiled shader graph, if the material has one.
    pub fn shader(&self) -> Option<&ShaderProgram> {
        self.shader.as_ref()
    }

    /// This program with its shader graph's drives applied at `input`, after textures (call it on
    /// [`Self::textured_with`]'s result): a drive replaces the field it targets. `sample(k, uv)`
    /// reads texture `k` of the shader's textures.
    pub fn driven(
        &self,
        input: &ShaderIn,
        sample: &dyn Fn(usize, [f32; 2]) -> [f32; 4],
    ) -> DrivenPoint {
        self.driven_in(input, sample, &NoScene)
    }

    /// [`Self::driven`] with the graph's scene reads from `scene` (M21 21.15).
    pub fn driven_in(
        &self,
        input: &ShaderIn,
        sample: &dyn Fn(usize, [f32; 2]) -> [f32; 4],
        scene: &dyn SceneSource,
    ) -> DrivenPoint {
        match &self.shader {
            Some(shader) => self.with_drives(&shader.eval_in(input, sample, scene)),
            None => self.with_drives(&[]),
        }
    }

    /// This program with `drives` (its graph's values at a point) applied; drives naming no node
    /// (the vertex stage, `fog.density`) are left to the caller.
    pub fn with_drives(&self, drives: &[Driven]) -> DrivenPoint {
        let mut out = DrivenPoint {
            program: self.clone(),
            normals: vec![None; self.slabs.len()],
            occlusion: vec![None; self.slabs.len()],
        };
        for d in drives {
            if Stage::of(&d.target) != Stage::Pixel || d.target == FOG_DENSITY {
                continue;
            }
            let Some((node, field)) = d.target.rsplit_once('.') else {
                continue;
            };
            out.apply(node, field, d.value.c);
        }
        out
    }

    /// How far its World Position Offset may move a vertex, in metres (`None`: it moves none;
    /// M21 21.13).
    pub fn displacement(&self) -> Option<f32> {
        self.displacement
    }

    /// The length the GPU clamps its World Position Offset to (M21 21.84): the bound in world
    /// units, else unclamped (a bound that follows the instance only sizes culling; a bound of 0
    /// is none, as Unreal's Max World Position Offset Displacement 0, M21 21.100).
    pub fn offset_clamp(&self) -> Option<f32> {
        let bound = self.displacement?;
        Some(match self.scaling.clamps() && bound > 0.0 {
            true => bound,
            false => f32::MAX,
        })
    }

    /// How far its World Position Offset may move a vertex of an instance whose largest axis
    /// scale is `scale`, of a mesh of `radius` (its own units), in world units (M21 21.84).
    pub fn offset_reach(&self, scale: f32, radius: f32) -> Option<f32> {
        Some(self.scaling.reach(self.displacement?, scale, radius))
    }

    /// The World Position Offset at vertex `input` (world space, clamped to
    /// [`Self::offset_clamp`]), the CPU oracle of the GPU's vertex stage (`None`: no offset).
    pub fn world_position_offset(&self, input: &ShaderIn) -> Option<[f32; 3]> {
        self.shader
            .as_ref()?
            .eval_offset(input, self.offset_clamp()?)
    }

    /// Whether its graph pushes its pixels' depth (Pixel Depth Offset, M21 21.71).
    pub fn offsets_depth(&self) -> bool {
        self.shader
            .as_ref()
            .is_some_and(|s| s.depth_drive().is_some())
    }

    /// The Pixel Depth Offset at pixel `input` in metres (0 or more), the CPU oracle of the GPU's
    /// depth write, with the graph's textures read through `sample` (`None`: no offset).
    pub fn pixel_depth_offset(
        &self,
        input: &ShaderIn,
        sample: &dyn Fn(usize, [f32; 2]) -> [f32; 4],
    ) -> Option<f32> {
        self.shader.as_ref()?.eval_depth_offset(input, sample)
    }

    /// Closures evaluated per pixel (one per slab use).
    pub fn closures(&self) -> usize {
        self.slabs.len()
    }

    /// The slabs, by node name, in op order.
    pub fn slabs(&self) -> &[(String, Slab)] {
        &self.slabs
    }

    /// The slabs' factors, for writing (decals).
    pub(crate) fn slabs_mut(&mut self) -> impl Iterator<Item = &mut Slab> {
        self.slabs.iter_mut().map(|(_, s)| s)
    }

    /// The postfix ops.
    pub fn ops(&self) -> &[Op] {
        &self.ops
    }

    /// This program with sampled texels applied to its factors, as the renderer's `load_closure`
    /// does (`texel` gives a texture's linear RGBA at the shaded point; None leaves the factor).
    /// Normal and occlusion textures are left in place for the caller.
    pub fn textured(&self, texel: &dyn Fn(&AssetRef) -> Option<[f32; 4]>) -> Self {
        self.textured_with(&|slot| texel(slot.texture))
    }

    /// [`Self::textured`], with each texture's slot: its UV settings and the slab's projection
    /// (M5 5.0), so the caller reads it where the renderer does (`uv::sample_slot`).
    pub fn textured_with(&self, texel: &dyn Fn(&TextureSlot) -> Option<[f32; 4]>) -> Self {
        let read = |t: &mut Option<AssetRef>, uv: TextureUv, triplanar: Option<Triplanar>| {
            t.take().and_then(|texture| {
                texel(&TextureSlot {
                    texture: &texture,
                    uv,
                    triplanar,
                })
            })
        };
        let mut out = self.clone();
        for (_, slab) in &mut out.slabs {
            let projection = slab.triplanar;
            if let Some([r, g, b, a]) =
                read(&mut slab.base_color_texture, slab.base_color_uv, projection)
            {
                let c = &mut slab.base_color;
                *c = [c[0] * r, c[1] * g, c[2] * b, c[3] * a];
            }
            if let Some([r, g, b, _]) =
                read(&mut slab.emissive_texture, slab.emissive_uv, projection)
            {
                let e = &mut slab.emissive;
                *e = [e[0] * r, e[1] * g, e[2] * b];
            }
            if let Some([_, g, b, _]) = read(
                &mut slab.metallic_roughness_texture,
                slab.metallic_roughness_uv,
                projection,
            ) {
                slab.metallic = (slab.metallic * b).clamp(0.0, 1.0);
                slab.roughness = (slab.roughness * g).clamp(0.0, 1.0);
            }
        }
        for op in &mut out.ops {
            if let Op::Horizontal {
                mix,
                mix_texture,
                mix_uv,
            } = op
                && let Some([r, ..]) = read(mix_texture, *mix_uv, None)
            {
                *mix *= r;
            }
        }
        out
    }

    /// Whether shading reads anything per point: a texture [`Self::textured`] applies (base
    /// color, emission, metallic-roughness or a mix texture) or a shader graph.
    pub fn samples_textures(&self) -> bool {
        self.shader.is_some() || self.sampled_textures().next().is_some()
    }

    /// The shader graph's textures, in the order [`Self::driven`]'s `sample` numbers them.
    pub fn shader_textures(&self) -> &[AssetRef] {
        &self.shader_textures
    }

    /// The textures [`Self::textured`] and [`Self::driven`] read, in slab, op then shader order
    /// (may repeat).
    pub fn sampled_textures(&self) -> impl Iterator<Item = &AssetRef> {
        let slabs = self.slabs.iter().flat_map(|(_, s)| {
            [
                &s.base_color_texture,
                &s.emissive_texture,
                &s.metallic_roughness_texture,
            ]
        });
        let mixes = self.ops.iter().map(|op| match op {
            Op::Horizontal { mix_texture, .. } => mix_texture,
            _ => &None,
        });
        slabs.chain(mixes).flatten().chain(&self.shader_textures)
    }

    /// The custom-lit slabs' ramp textures (M21 21.16), read per light rather than per point.
    pub fn ramp_textures(&self) -> impl Iterator<Item = &AssetRef> {
        self.slabs
            .iter()
            .filter_map(|(_, s)| s.light.as_ref()?.ramp())
    }

    /// Whether slab alpha is coverage (blended and additive materials).
    pub fn blends(&self) -> bool {
        self.blend
    }

    /// Shades a point with normal `n`, view `v` and light `l` (factor values; no textures).
    pub fn eval(&self, n: Vec3, v: Vec3, l: Vec3) -> Shaded {
        self.eval_scaled(n, v, l, 1.0)
    }

    /// [`Self::eval`] with the specular lobes scaled by `specular` (M21 21.81: a light's
    /// specular scale).
    pub fn eval_scaled(&self, n: Vec3, v: Vec3, l: Vec3, specular: f32) -> Shaded {
        let n = n.normalize_or_zero();
        let (cos_v, cos_l) = (n.dot(v.normalize_or_zero()), n.dot(l.normalize_or_zero()));
        self.run(|slab| Entry {
            color: eval_slab_scaled(slab, n, v, l, specular),
            emissive: emission(slab),
            alpha: slab.base_color[3],
            through_v: slab_transmittance(slab, cos_v),
            through_l: slab_transmittance(slab, cos_l),
        })
    }

    /// Shades a point lit by one light (M21 21.16): each slab's `eval` × the light's colour and
    /// attenuation, or a custom-lit slab's own response, combined as [`Self::eval`] combines them.
    pub fn eval_light(
        &self,
        n: Vec3,
        v: Vec3,
        light: &LightSample,
        inputs: &dyn LightInputs,
    ) -> Shaded {
        let n = n.normalize_or_zero();
        let l = light.direction;
        let scale = light.color * light.attenuation.max(0.0);
        let (cos_v, cos_l) = (n.dot(v.normalize_or_zero()), n.dot(l.normalize_or_zero()));
        self.run(|slab| Entry {
            color: match &slab.light {
                Some(model) => custom_light(slab, model, (n, v), light, inputs),
                None => eval_slab(slab, n, v, l) * scale,
            },
            emissive: emission(slab),
            alpha: slab.base_color[3],
            through_v: slab_transmittance(slab, cos_v),
            through_l: slab_transmittance(slab, cos_l),
        })
    }

    /// Whether a slab is custom-lit (M21 21.16): lights must go through [`Self::eval_light`].
    pub fn custom_lit(&self) -> bool {
        self.slabs.iter().any(|(_, s)| s.light.is_some())
    }

    /// The light inputs at `input` for [`Self::eval_light`]: the light function runs this
    /// program's shader graph there (`sample` reads its textures), `ramp` reads ramp textures.
    pub fn light_inputs<'a>(
        &'a self,
        input: &'a ShaderIn,
        sample: &'a dyn Fn(usize, [f32; 2]) -> [f32; 4],
        ramp: &'a dyn Fn(&AssetRef, f32) -> Vec3,
    ) -> ProgramLight<'a> {
        ProgramLight {
            shader: self.shader.as_ref(),
            input,
            sample,
            ramp,
        }
    }

    /// The surface without lighting: each slab's albedo and emission, combined by the operators
    /// as seen at normal incidence (unlit materials and the albedo view).
    pub fn unlit(&self) -> Shaded {
        self.run(|slab| {
            let through = slab_transmittance(slab, 1.0);
            Entry {
                color: albedo(slab),
                emissive: emission(slab),
                alpha: slab.base_color[3],
                through_v: through,
                through_l: through,
            }
        })
    }

    /// Runs the ops with `entry` giving each slab's value (made coverage when blending).
    fn run(&self, entry: impl Fn(&Slab) -> Entry) -> Shaded {
        let mut stack: Vec<Entry> = Vec::with_capacity(self.slabs.len());
        for op in &self.ops {
            let next = match *op {
                Op::Slab(i) => self.covered(entry(&self.slabs[i].1)),
                Op::Vertical => pop2(&mut stack, Entry::layer),
                Op::Horizontal { mix, .. } => pop2(&mut stack, |a, b| a.mix(b, mix)),
                Op::Coverage { coverage } => stack.pop().unwrap_or_default().cover(coverage),
            };
            stack.push(next);
        }
        let top = stack.pop().unwrap_or_default();
        debug_assert!(stack.is_empty(), "a program leaves one result");
        Shaded {
            color: top.color,
            emissive: top.emissive,
            alpha: top.alpha,
        }
    }

    /// A slab's entry, its alpha made coverage when the material blends.
    fn covered(&self, solid: Entry) -> Entry {
        if self.blend {
            solid.cover(solid.alpha).with_alpha(solid.alpha)
        } else {
            solid
        }
    }
}

/// A program's light inputs at one point ([`MaterialProgram::light_inputs`]).
pub struct ProgramLight<'a> {
    shader: Option<&'a ShaderProgram>,
    input: &'a ShaderIn,
    sample: &'a dyn Fn(usize, [f32; 2]) -> [f32; 4],
    ramp: &'a dyn Fn(&AssetRef, f32) -> Vec3,
}

impl LightInputs for ProgramLight<'_> {
    fn ramp(&self, texture: &AssetRef, u: f32) -> Vec3 {
        (self.ramp)(texture, u)
    }

    fn function(&self, light: &concordia_material_graph::ShaderLight) -> [Vec3; 2] {
        let input = ShaderIn {
            light: *light,
            ..*self.input
        };
        self.shader
            .and_then(|s| s.eval_light(&input, self.sample))
            .map_or([Vec3::ZERO; 2], |d| d.map(Vec3::from_array))
    }
}

impl DrivenPoint {
    /// Sets `node`'s `field` to `v` everywhere the node is used.
    fn apply(&mut self, node: &str, field: &str, v: [f32; 4]) {
        let p = &mut self.program;
        for (i, (name, slab)) in p.slabs.iter_mut().enumerate() {
            if name != node {
                continue;
            }
            match field {
                "normal" => self.normals[i] = Some([v[0], v[1], v[2]]),
                "occlusion" => self.occlusion[i] = Some(unit(v[0])),
                _ => drive_slab(slab, field, v),
            }
        }
        for (op, name) in p.ops.iter_mut().zip(&p.op_nodes) {
            match op {
                Op::Horizontal { mix, .. } if name == node && field == "mix" => *mix = unit(v[0]),
                Op::Coverage { coverage } if name == node && field == "coverage" => {
                    *coverage = unit(v[0]);
                }
                _ => {}
            }
        }
    }
}

/// x in 0..1 (non-finite values read 0), as the GPU's `drive_unit`.
fn unit(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// x at or above 0 (non-finite values read 0), as the GPU's `drive_positive`.
fn positive(x: f32) -> f32 {
    if x.is_finite() { x.max(0.0) } else { 0.0 }
}

/// Sets a slab factor from a drive (ranges as the material's own: colours 0..1, emission ≥ 0).
fn drive_slab(slab: &mut Slab, field: &str, v: [f32; 4]) {
    match field {
        "base_color" => slab.base_color = v.map(unit),
        "metallic" => slab.metallic = unit(v[0]),
        "roughness" => slab.roughness = unit(v[0]),
        "specular" => slab.specular = unit(v[0]),
        "emissive" => slab.emissive = [v[0], v[1], v[2]].map(positive),
        "emissive_strength" => slab.emissive_strength = positive(v[0]),
        "transmittance" => slab.transmittance = [v[0], v[1], v[2]].map(unit),
        _ => debug_assert!(false, "validated drives name known fields: {field}"),
    }
}

fn albedo(slab: &Slab) -> Vec3 {
    let [r, g, b, _] = slab.base_color;
    let base = Vec3::new(r, g, b);
    let medium = Vec3::ONE - Vec3::from_array(slab.transmittance);
    base * medium.lerp(Vec3::ONE, slab.metallic)
}

fn emission(slab: &Slab) -> Vec3 {
    Vec3::from_array(slab.emissive) * slab.emissive_strength
}

/// One stack value: reflected and emitted light, coverage, and transmittance toward v and l.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Entry {
    color: Vec3,
    emissive: Vec3,
    alpha: f32,
    through_v: Vec3,
    through_l: Vec3,
}

impl Default for Entry {
    /// Nothing: no light, no coverage, everything passes.
    fn default() -> Self {
        Self {
            color: Vec3::ZERO,
            emissive: Vec3::ZERO,
            alpha: 0.0,
            through_v: Vec3::ONE,
            through_l: Vec3::ONE,
        }
    }
}

impl Entry {
    /// `self` layered over `bottom`.
    fn layer(self, bottom: Self) -> Self {
        Self {
            color: self.color + self.through_v * self.through_l * bottom.color,
            emissive: self.emissive + self.through_v * bottom.emissive,
            alpha: 1.0 - (1.0 - self.alpha) * (1.0 - bottom.alpha),
            through_v: self.through_v * bottom.through_v,
            through_l: self.through_l * bottom.through_l,
        }
    }

    /// `self` and `b` side by side, `mix` of the surface being `b`.
    fn mix(self, b: Self, mix: f32) -> Self {
        Self {
            color: self.color.lerp(b.color, mix),
            emissive: self.emissive.lerp(b.emissive, mix),
            alpha: self.alpha + (b.alpha - self.alpha) * mix,
            through_v: self.through_v.lerp(b.through_v, mix),
            through_l: self.through_l.lerp(b.through_l, mix),
        }
    }

    /// `self` covering `coverage` of the surface.
    fn cover(self, coverage: f32) -> Self {
        Self::default().mix(self, coverage)
    }

    fn with_alpha(self, alpha: f32) -> Self {
        Self { alpha, ..self }
    }
}

/// Pops b then a and combines them as `f(a, b)`.
fn pop2(stack: &mut Vec<Entry>, f: impl Fn(Entry, Entry) -> Entry) -> Entry {
    let b = stack.pop().unwrap_or_default();
    let a = stack.pop().unwrap_or_default();
    f(a, b)
}
