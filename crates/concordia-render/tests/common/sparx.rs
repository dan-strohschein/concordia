//! Sparx scenes for render tests (M11 11.8): an effect whose particles are placed exactly by a
//! test project module, `place` (particle `id` at `start + id * step`, with a fixed velocity,
//! size and alternating colors), and an entity playing it in a play-world stand-in.

use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_render::{MemoryAssets, Renderer};
use concordia_sparx::engine::{EffectCull, ParticleStep, VfxEffect, VfxRuntime};
use concordia_sparx::module::read_module;
use concordia_sparx::module_import::ProjectModule;

use super::Scene;

/// One particle step of this length (seconds).
pub const DT: f32 = 1.0 / 60.0;

const PLACE: &str = r#"ModuleDescriptor(
    doc: "Places particle `id` at `start + id * step` with a fixed velocity and size, colored `even` or `odd` by its id.",
    interfaces: [],
    params: {
        "color_even": (default: Float4((1.0, 1.0, 1.0, 1.0)), doc: "Even ids' color.", range: None, ty: Float4),
        "color_odd": (default: Float4((1.0, 1.0, 1.0, 1.0)), doc: "Odd ids' color.", range: None, ty: Float4),
        "size": (default: Float2((1.0, 1.0)), doc: "Width and height.", range: None, ty: Float2),
        "start": (default: Float3((0.0, 0.0, 0.0)), doc: "Particle 0's position.", range: None, ty: Float3),
        "step": (default: Float3((0.0, 0.0, 0.0)), doc: "From one id to the next.", range: None, ty: Float3),
        "velocity": (default: Float3((0.0, 0.0, 0.0)), doc: "Every particle's velocity.", range: None, ty: Float3),
    },
    reads: { "id": U32 },
    stages: [Spawn],
    writes: { "color": Float4, "position": Float3, "size": Float2, "velocity": Float3 },
)"#;

const PLACE_SLANG: &str =
    "void place(in PlaceReads r, inout PlaceWrites w, PlaceParams p, SparxCtx ctx)
{
    w.position = p.start + p.step * float(r.id);
    w.velocity = p.velocity;
    w.size = p.size;
    w.color = (r.id % 2u) == 0u ? p.color_even : p.color_odd;
}
";

const CELL: &str = r#"ModuleDescriptor(
    doc: "Sets the flipbook frame.",
    interfaces: [],
    params: { "cell": (default: U32(0), doc: "The frame.", range: None, ty: U32) },
    reads: {},
    stages: [Spawn],
    writes: { "frame": U32 },
)"#;

const CELL_SLANG: &str = "void cell(in CellReads r, inout CellWrites w, CellParams p, SparxCtx ctx)
{
    w.frame = p.cell;
}
";

/// Adds project module `name` to `assets`.
pub fn module(assets: &mut MemoryAssets, name: &str, descriptor: &str, source: &str) -> AssetRef {
    let descriptor = read_module(descriptor).unwrap_or_else(|e| panic!("{name}: {e:#?}"));
    assets.insert_vfx_module(
        name,
        ProjectModule {
            name: name.to_owned(),
            descriptor,
            source: source.to_owned(),
        },
    )
}

/// A sprite emitter of `count` particles placed by `place`.
#[derive(Debug, Clone)]
pub struct Sprites {
    pub count: u32,
    pub start: Vec3,
    pub step: Vec3,
    pub velocity: Vec3,
    pub size: [f32; 2],
    pub even: [f32; 4],
    pub odd: [f32; 4],
    /// The sprite renderer's fields after `material` (e.g. `blend: Additive, lighting: Unlit,
    /// facing: Camera, sort: None`).
    pub renderer: String,
    /// The flipbook frame every particle shows (declares the `frame` attribute).
    pub cell: Option<u32>,
    /// `Local` (moving with the entity) or `World`.
    pub sim_space: &'static str,
    /// More Spawn and Update stack entries (each starting with `, `).
    pub spawn_more: String,
    pub update_more: String,
    /// When the burst fires (emitter seconds).
    pub burst_at: f32,
    /// A whole renderer in place of the sprite (e.g. a `Mesh(..)`; `{material}` is replaced).
    pub raw_renderer: Option<String>,
}

impl Default for Sprites {
    fn default() -> Self {
        Self {
            count: 1,
            start: Vec3::ZERO,
            step: Vec3::ZERO,
            velocity: Vec3::ZERO,
            size: [1.0, 1.0],
            even: [1.0; 4],
            odd: [1.0; 4],
            renderer: "blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: None"
                .into(),
            cell: None,
            sim_space: "Local",
            spawn_more: String::new(),
            update_more: String::new(),
            burst_at: 0.0,
            raw_renderer: None,
        }
    }
}

fn f3(v: Vec3) -> String {
    format!("Float3(({:?}, {:?}, {:?}))", v.x, v.y, v.z)
}

fn f4(v: [f32; 4]) -> String {
    format!("Float4(({:?}, {:?}, {:?}, {:?}))", v[0], v[1], v[2], v[3])
}

impl Sprites {
    /// The effect's `.vfx.ron` text, drawing with `material`.
    pub fn text(&self, material: &AssetRef, place: &AssetRef, cell: Option<&AssetRef>) -> String {
        let place_args = format!(
            r#"{{ "start": Lit({}), "step": Lit({}), "velocity": Lit({}), "size": Lit(Float2(({:?}, {:?}))), "color_even": Lit({}), "color_odd": Lit({}) }}"#,
            f3(self.start),
            f3(self.step),
            f3(self.velocity),
            self.size[0],
            self.size[1],
            f4(self.even),
            f4(self.odd),
        );
        let (attributes, cell_module) = match (self.cell, cell) {
            (Some(n), Some(c)) => (
                r#"attributes: { "frame": U32 },"#.to_owned(),
                format!(r#", (module: "{c}", args: {{ "cell": Lit(U32({n})) }})"#),
            ),
            _ => (String::new(), String::new()),
        };
        format!(
            r#"Effect(version: 1, emitters: {{ "e": (capacity: {capacity}, sim_space: {sim_space},
                bounds: (min: (-20.0, -20.0, -20.0), max: (20.0, 20.0, 20.0)),
                spawn: [Burst(at: {burst_at:?}, count: {count})],
                {attributes}
                spawn_stack: [
                    (module: "builtin:vfx-module/init_lifetime", args: {{ "shortest": Lit(F32(1000.0)), "longest": Lit(F32(1000.0)) }}),
                    (module: "{place}", args: {place_args}){cell_module}{spawn_more}
                ],
                update_stack: [{update_more}],
                renderers: [{renderer}]) }})"#,
            capacity = self.count.max(1),
            count = self.count,
            renderer = match &self.raw_renderer {
                Some(raw) => raw.replace("{material}", &material.to_string()),
                None => format!("Sprite(material: \"{material}\", {})", self.renderer),
            },
            sim_space = self.sim_space,
            burst_at = self.burst_at,
            spawn_more = self.spawn_more,
            update_more = self.update_more.trim_start_matches(", "),
        )
    }

    /// Adds the effect (and its modules) to `scene`'s assets; returns the effect.
    pub fn add(&self, scene: &mut Scene, material: &AssetRef, name: &str) -> AssetRef {
        self.add_edited(scene, material, name, |t| t)
    }

    /// [`Sprites::add`] with the effect's text passed through `edit` first.
    pub fn add_edited(
        &self,
        scene: &mut Scene,
        material: &AssetRef,
        name: &str,
        edit: impl FnOnce(String) -> String,
    ) -> AssetRef {
        let place = module(&mut scene.assets, "place", PLACE, PLACE_SLANG);
        let cell = module(&mut scene.assets, "cell", CELL, CELL_SLANG);
        let text = edit(self.text(material, &place, Some(&cell)));
        let effect =
            concordia_sparx::read_effect(&text).unwrap_or_else(|e| panic!("{e:#?}\n{text}"));
        scene.assets.insert_effect(name, effect)
    }

    /// Where particle `id` is after `steps` steps (relative to the effect's entity).
    pub fn position(&self, id: u32, steps: u32) -> Vec3 {
        self.start + self.step * id as f32 + self.velocity * (DT * steps as f32)
    }
}

/// A generation no earlier call returned: a variant played by the same entity under the same
/// effect name in one renderer is then a new instance (a restart), not a reload that keeps the
/// last variant's particles (M11 11.11b).
pub fn fresh_generation() -> u32 {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// An entity at `at` playing `effect` (with its runtime, as play gives it; `generation` restarts).
pub fn play(scene: &mut Scene, effect: &AssetRef, at: Vec3, generation: u32) -> EntityId {
    let id = scene.entity(at, Quat::IDENTITY, Vec3::ONE);
    scene
        .world
        .insert(
            id,
            VfxEffect {
                effect: effect.clone(),
                playing: true,
                params: Default::default(),
                seed: Some(7),
                cull: EffectCull::Simulate,
                finish: Default::default(),
                prewarm: true,
            },
        )
        .unwrap();
    scene
        .world
        .insert(
            id,
            VfxRuntime {
                generation,
                ..VfxRuntime::default()
            },
        )
        .unwrap();
    id
}

/// Queues `n` particle steps, numbered from `first`.
pub fn steps(r: &mut Renderer, first: u64, n: u64) {
    let steps: Vec<ParticleStep> = (first..first + n)
        .map(|step| ParticleStep {
            step,
            tick: step,
            dt: DT,
        })
        .collect();
    r.queue_particle_steps(&steps, 64);
}

/// sRGB byte to linear.
pub fn linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    match c <= 0.04045 {
        true => c / 12.92,
        false => ((c + 0.055) / 1.055).powf(2.4),
    }
}
