//! Sparx's renderers (M11 11.8, ADR-0241 items 5, 7 and 8): sprite pipelines, the per-draw
//! description the vertex stage pulls with (`sparx_draw.slang`'s `SpriteRow`), the indirect draw
//! of one instance slice, and the CPU mirror of a sprite's corners.

use concordia_core::math::Vec3;
use concordia_rhi::{
    BlendMode, Buffer, ColorWrites, Command, CompareOp, CullMode, DepthState, Device,
    GraphicsPipelineDesc, Pipeline, SampleCount,
};
use concordia_shaders::{ShaderCompiler, Stage};
use concordia_sparx::format::{Blend, Facing, Flipbook, Lighting};
use concordia_sparx::layout::AttributeLayout;

use crate::RenderError;
use crate::pipelines::{DEPTH, HDR, MOTION};

/// Words of one [`SpriteRow`] (`sparx_draw.slang`'s seven `uint4`s).
pub const SPRITE_ROW_WORDS: usize = 28;
/// What a sprite whose size attribute no module writes measures, in metres, both ways.
pub const FALLBACK_SIZE: f32 = 0.1;
/// An attribute the layout doesn't hold (`SPARX_NO_ATTRIBUTE`).
pub const NO_ATTRIBUTE: u32 = u32::MAX;
const FACING_VELOCITY: u32 = 1;
const FACING_AXIS: u32 = 2;
const LIT: u32 = 4;
const ADDITIVE: u32 = 8;
const CLIP: u32 = 16;
const OPAQUE: u32 = 32;

/// The push constants of a sprite draw (`SparxDrawPush`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SparxDrawPush {
    /// The frame block.
    pub frame: u32,
    /// The materials buffer.
    pub materials: u32,
    /// The material's first row.
    pub material: u32,
    /// The frame's sprite rows.
    pub rows: u32,
    /// This draw's row.
    pub row: u32,
}

concordia_shaders::shader_struct!(SparxDrawPush {
    frame,
    materials,
    material,
    rows,
    row
});

impl SparxDrawPush {
    /// The push constant bytes.
    pub fn bytes(&self) -> Vec<u8> {
        [
            self.frame,
            self.materials,
            self.material,
            self.rows,
            self.row,
        ]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect()
    }
}

/// One sprite draw's description: where its particles are and how they look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteRow {
    /// The pool's attribute regions.
    pub attributes: u32,
    /// The list the particles are read through (the alive lists, or the sorted ones).
    pub list: u32,
    /// The list's words per slice.
    pub list_stride: u32,
    /// Per slice: its world matrix.
    pub instances: u32,
    /// The camera prepass's depth for soft fade (`None`: no fade).
    pub scene_depth: Option<u32>,
    /// Slots per slice.
    pub capacity: u32,
    /// Words of one slice's attributes.
    pub pool_words: u32,
    /// Word offsets of position, velocity, size, color, rotation, frame, age and lifetime.
    pub attrs: [u32; 8],
    /// Facing, lighting and blending.
    pub style: SpriteStyle,
    /// A mesh particle's streams and orientation (`None`: a sprite).
    pub mesh: Option<MeshStreams>,
}

/// A mesh particle renderer's mesh streams (bindless) and how each mesh turns (M11 11.8.3).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshStreams {
    /// Positions (`float3` per vertex).
    pub positions: u32,
    /// Normals.
    pub normals: u32,
    /// UVs (`float2`).
    pub uvs: u32,
    /// How each mesh turns.
    pub orient: concordia_sparx::format::Orient,
}

/// How a sprite renderer draws, from its `RendererDesc::Sprite`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteStyle {
    /// How it blends.
    pub blend: Blend,
    /// Lit or unlit.
    pub lighting: Lighting,
    /// Which way it faces.
    pub facing: Facing,
    /// Its flipbook grid.
    pub flipbook: Option<Flipbook>,
    /// Its fade distance.
    pub soft_fade: Option<f32>,
}

impl SpriteRow {
    /// The word offsets the vertex stage reads in a slice's region: `size` and `color` from the
    /// renderer's attributes, `frame` from the custom attribute of that name; [`NO_ATTRIBUTE`]
    /// where the layout doesn't hold one.
    pub fn attribute_words(layout: &AttributeLayout, size: &str, color: &str) -> [u32; 8] {
        let at = |name: &str| {
            layout
                .region(name)
                .map_or(NO_ATTRIBUTE, |r| (r.offset / 4) as u32)
        };
        [
            at("position"),
            at("velocity"),
            at(size),
            at(color),
            at("rotation"),
            at("frame"),
            at("age"),
            at("lifetime"),
        ]
    }

    /// The row's words.
    pub fn words(&self) -> [u32; SPRITE_ROW_WORDS] {
        let s = &self.style;
        let (facing, axis) = match s.facing {
            Facing::Camera => (0, [0.0; 3]),
            Facing::Velocity => (FACING_VELOCITY, [0.0; 3]),
            Facing::Axis(a) => (FACING_AXIS, a),
        };
        let flags = facing
            | if self.mesh.is_some() { OPAQUE } else { 0 }
            | if s.lighting == Lighting::Lit { LIT } else { 0 }
            | match s.blend {
                Blend::Additive => ADDITIVE,
                Blend::AlphaClip => CLIP,
                Blend::PremultipliedAlpha => 0,
            };
        let depth = match (self.scene_depth, s.soft_fade) {
            (Some(d), Some(_)) => d + 1,
            _ => 0,
        };
        let grid = s.flipbook.map_or([1, 1], |f| [f.columns, f.rows]);
        let a = self.attrs;
        let mesh = self.mesh.map_or([0; 4], |m| {
            let orient = match m.orient {
                concordia_sparx::format::Orient::None => 0,
                concordia_sparx::format::Orient::Velocity => 1,
                concordia_sparx::format::Orient::Rotation => 2,
            };
            [m.positions, m.normals, m.uvs, orient]
        });
        [
            self.attributes,
            self.list,
            self.instances,
            depth,
            self.capacity,
            self.list_stride,
            self.pool_words,
            flags,
            a[0],
            a[1],
            a[2],
            a[3],
            a[4],
            a[5],
            a[6],
            a[7],
            axis[0].to_bits(),
            axis[1].to_bits(),
            axis[2].to_bits(),
            s.soft_fade.unwrap_or(0.0).to_bits(),
            grid[0],
            grid[1],
            0,
            0,
            mesh[0],
            mesh[1],
            mesh[2],
            mesh[3],
        ]
    }
}

/// The indirect draw of slice `slice`'s particles (`sparx_finalize`'s arguments: six vertices,
/// the alive count, first instance `slice * capacity`).
pub fn slice_draw(draws: Buffer, slice: u32) -> Command {
    Command::DrawIndirect {
        args: draws,
        offset: u64::from(slice) * concordia_rhi::DRAW_INDIRECT_BYTES,
    }
}

/// The indexed indirect draw of slice `slice`'s mesh particles (`sparx_mesh_args`' arguments).
pub fn slice_mesh_draw(indices: Buffer, args: Buffer, slice: u32) -> Command {
    Command::DrawIndexedIndirect {
        indices,
        args,
        offset: u64::from(slice) * concordia_rhi::DRAW_INDEXED_INDIRECT_BYTES,
    }
}

/// The same draw issued directly with a known alive count (the vertex-pulling check, V2).
pub fn slice_draw_direct(slice: u32, capacity: u32, alive: u32) -> Command {
    let first = slice * capacity;
    Command::Draw {
        vertices: 0..6,
        instances: first..first + alive,
    }
}

/// A sprite's four corners in world space (bottom left, bottom right, top right, top left), as
/// `sparx_sprite_vs` places them: `size` wide and high around `center`; facing the camera (whose
/// right and up are `camera`) turned by `rotation`, or with its height along `velocity` or a
/// fixed axis and its width across the view from `eye` (facing the camera where that is
/// degenerate).
pub fn sprite_corners(
    (center, size, rotation): (Vec3, [f32; 2], f32),
    facing: Facing,
    velocity: Vec3,
    (eye, camera): (Vec3, [Vec3; 2]),
) -> [Vec3; 4] {
    let along = match facing {
        Facing::Camera => Vec3::ZERO,
        Facing::Velocity => velocity,
        Facing::Axis(a) => Vec3::from_array(a),
    };
    let to_eye = eye - center;
    let across = along.cross(to_eye);
    let degenerate = along.length_squared() < 1e-12
        || across.length_squared() < 1e-12 * along.length_squared() * to_eye.length_squared();
    let (right, up) = match facing {
        Facing::Camera => turned(camera, rotation),
        _ if degenerate => turned(camera, rotation),
        _ => {
            let up = along.normalize();
            (up.cross(to_eye).normalize(), up)
        }
    };
    [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
        .map(|(u, v)| center + right * ((u - 0.5) * size[0]) + up * ((v - 0.5) * size[1]))
}

fn turned([right, up]: [Vec3; 2], rotation: f32) -> (Vec3, Vec3) {
    let (s, c) = rotation.sin_cos();
    (right * c + up * s, up * c - right * s)
}

/// The sprite pipelines, one per blend and sample count, made on first use; ribbons use the same
/// pipelines with their own vertex stage (`sparx_ribbon_vs`).
#[derive(Debug)]
pub(crate) struct SpritePipelines {
    vertex: &'static str,
    shaders: Option<(concordia_rhi::ShaderSource, concordia_rhi::ShaderSource)>,
    made: std::collections::BTreeMap<(u8, u8, bool), Pipeline>,
    mesh_vs: Option<concordia_rhi::ShaderSource>,
    meshes: std::collections::BTreeMap<(u8, bool), Pipeline>,
}

impl Default for SpritePipelines {
    fn default() -> Self {
        Self::with_vertex("sparx_sprite_vs")
    }
}

impl SpritePipelines {
    /// Pipelines whose vertex stage is `sparx_draw.slang`'s `vertex` entry.
    pub(crate) fn with_vertex(vertex: &'static str) -> Self {
        Self {
            vertex,
            shaders: None,
            made: std::collections::BTreeMap::new(),
            mesh_vs: None,
            meshes: std::collections::BTreeMap::new(),
        }
    }

    /// The pipeline drawing `blend` sprites into the forward pass's targets at `samples`: depth
    /// tested, never written, no face culling; colour only (motion stays the opaque scene's). In
    /// an overdraw view (`counts`) every sprite adds, untested, as the scene's surfaces do there.
    pub(crate) fn get(
        &mut self,
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
        (blend, counts): (Blend, bool),
        samples: SampleCount,
    ) -> Result<Pipeline, RenderError> {
        let key = (blend as u8, samples.get(), counts);
        if let Some(p) = self.made.get(&key) {
            return Ok(*p);
        }
        if self.shaders.is_none() {
            let stage = |entry, stage| {
                crate::pipelines::compile(device, compiler, "sparx_draw.slang", entry, stage)
                    .map(|m| m.source())
            };
            self.shaders = Some((
                stage(self.vertex, Stage::Vertex)?,
                stage("sparx_sprite_fs", Stage::Fragment)?,
            ));
        }
        let Some((vertex, fragment)) = self.shaders.clone() else {
            return Err(RenderError::Sparx("sprite shaders missing".into()));
        };
        let pipeline = device.create_graphics_pipeline(&GraphicsPipelineDesc {
            vertex,
            fragment: Some(fragment),
            color_formats: vec![HDR, MOTION],
            depth: Some(DepthState {
                format: DEPTH,
                compare: match counts {
                    true => CompareOp::Always,
                    false => CompareOp::GreaterEqual,
                },
                write: false,
            }),
            samples,
            cull: CullMode::None,
            blend: match (blend, counts) {
                (_, true) | (Blend::Additive, _) => BlendMode::Additive,
                (Blend::PremultipliedAlpha, _) => BlendMode::PremultipliedAlpha,
                (Blend::AlphaClip, _) => BlendMode::Opaque,
            },
            color_writes: ColorWrites::only(&[0])?,
            label: format!(
                "sparx {} {blend:?} x{}{}",
                self.vertex,
                samples.get(),
                if counts { " overdraw" } else { "" }
            ),
        })?;
        self.made.insert(key, pipeline);
        Ok(pipeline)
    }

    /// The pipeline drawing mesh particles (opaque: depth tested and written, back faces culled,
    /// every target written); in an overdraw view every mesh adds, untested.
    pub(crate) fn mesh(
        &mut self,
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
        counts: bool,
        samples: SampleCount,
    ) -> Result<Pipeline, RenderError> {
        let key = (samples.get(), counts);
        if let Some(p) = self.meshes.get(&key) {
            return Ok(*p);
        }
        // The fragment stage is the sprites'.
        self.get(device, compiler, (Blend::AlphaClip, false), samples)?;
        if self.mesh_vs.is_none() {
            let vs = crate::pipelines::compile(
                device,
                compiler,
                "sparx_draw.slang",
                "sparx_mesh_vs",
                Stage::Vertex,
            )?;
            self.mesh_vs = Some(vs.source());
        }
        let (Some(vertex), Some((_, fragment))) = (self.mesh_vs.clone(), self.shaders.clone())
        else {
            return Err(RenderError::Sparx("mesh particle shaders missing".into()));
        };
        let pipeline = device.create_graphics_pipeline(&GraphicsPipelineDesc {
            vertex,
            fragment: Some(fragment),
            color_formats: vec![HDR, MOTION],
            depth: Some(DepthState {
                format: DEPTH,
                compare: match counts {
                    true => CompareOp::Always,
                    false => CompareOp::GreaterEqual,
                },
                write: !counts,
            }),
            samples,
            cull: CullMode::Back,
            blend: match counts {
                true => BlendMode::Additive,
                false => BlendMode::Opaque,
            },
            color_writes: match counts {
                true => ColorWrites::only(&[0])?,
                false => ColorWrites::ALL,
            },
            label: format!(
                "sparx meshes x{}{}",
                samples.get(),
                if counts { " overdraw" } else { "" }
            ),
        })?;
        self.meshes.insert(key, pipeline);
        Ok(pipeline)
    }
}
