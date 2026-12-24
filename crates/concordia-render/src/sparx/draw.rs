//! Sparx's renderers (M11 11.8, ADR-0241 items 5, 7 and 8): sprite pipelines, the per-draw
//! description the vertex stage pulls with (`sparx_draw.slang`'s `SpriteRow`), the indirect draw
//! of one instance slice, and the CPU mirror of a sprite's corners.

use concordia_core::math::{Quat, Vec3};
use concordia_rhi::{
    BlendMode, Buffer, ColorWrites, Command, CompareOp, CullMode, DepthState, Device,
    GraphicsPipelineDesc, Pipeline, SampleCount,
};
use concordia_shaders::{ShaderCompiler, Stage};
use concordia_sparx::format::{Blend, Facing, Flipbook, Lighting, Orient};
use concordia_sparx::layout::AttributeLayout;

use crate::RenderError;
use crate::pipelines::{DEPTH, HDR, MOTION};

/// Words of one [`SpriteRow`] (`sparx_draw.slang`'s eleven `uint4`s).
pub const SPRITE_ROW_WORDS: usize = 44;
/// What a sprite whose size attribute no module writes measures, in metres, both ways.
pub const FALLBACK_SIZE: f32 = 0.1;
/// An attribute the layout doesn't hold (`SPARX_NO_ATTRIBUTE`).
pub const NO_ATTRIBUTE: u32 = u32::MAX;
const FACING_VELOCITY: u32 = 1;
const FACING_AXIS: u32 = 2;
const FACING_CUSTOM: u32 = 3;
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
    /// Word offset of the dynamic material parameters ([`NO_ATTRIBUTE`]: zero).
    pub params: u32,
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
    pub orient: Orient,
    /// The mesh's own turn, scale and spin axis (M21 21.47).
    pub pose: MeshPose,
}

/// A mesh renderer's placement of its mesh on each particle (Niagara's mesh Rotation and Scale).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshPose {
    /// The mesh's own turn.
    pub rotation: Quat,
    /// Its own scale per axis, before it turns.
    pub scale: Vec3,
    /// The axis the particle's rotation spins it about (unit).
    pub spin_axis: Vec3,
}

impl Default for MeshPose {
    fn default() -> Self {
        Self {
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            spin_axis: Vec3::Y,
        }
    }
}

impl MeshPose {
    /// A renderer's pose from its fields (a zero spin axis is +Y).
    pub fn new(rotation: [f32; 4], scale: [f32; 3], spin_axis: [f32; 3]) -> Self {
        let axis = Vec3::from_array(spin_axis);
        Self {
            rotation: Quat::from_array(rotation).normalize(),
            scale: Vec3::from_array(scale),
            spin_axis: axis.try_normalize().unwrap_or(Vec3::Y),
        }
    }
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
    /// The point of the quad on the particle, in texture coordinates (v down).
    pub pivot: [f32; 2],
}

impl SpriteRow {
    /// The word offsets the vertex stage reads in a slice's region: `size` and `color` from the
    /// renderer's attributes (only when some module writes them), `frame` from the custom
    /// attribute of that name; [`NO_ATTRIBUTE`] where the layout doesn't hold one.
    pub fn attribute_words(layout: &AttributeLayout, size: &str, color: &str) -> [u32; 8] {
        let at = |name: &str| Self::attribute_word(layout, name);
        [
            at("position"),
            at("velocity"),
            Self::written_word(layout, size),
            Self::written_word(layout, color),
            at("rotation"),
            at("frame"),
            at("age"),
            at("lifetime"),
        ]
    }

    /// The word offset of attribute `name` in a slice's region ([`NO_ATTRIBUTE`] if absent).
    pub fn attribute_word(layout: &AttributeLayout, name: &str) -> u32 {
        layout
            .region(name)
            .map_or(NO_ATTRIBUTE, |r| (r.offset / 4) as u32)
    }

    /// [`Self::attribute_word`] of an attribute some module writes; [`NO_ATTRIBUTE`] for one only
    /// read as zeroed (`collide_plane`'s `size`), so the draw takes its fallback (ADR-0547).
    pub fn written_word(layout: &AttributeLayout, name: &str) -> u32 {
        match layout.region(name) {
            Some(r) if r.written => (r.offset / 4) as u32,
            _ => NO_ATTRIBUTE,
        }
    }

    /// The row's words.
    pub fn words(&self) -> [u32; SPRITE_ROW_WORDS] {
        let s = &self.style;
        let (facing, axis, normal) = match s.facing {
            Facing::Camera => (0, [0.0; 3], [0.0; 3]),
            Facing::Velocity => (FACING_VELOCITY, [0.0; 3], [0.0; 3]),
            Facing::Axis(a) => (FACING_AXIS, a, [0.0; 3]),
            Facing::Custom { up, normal } => (FACING_CUSTOM, up, normal),
        };
        let flags = facing
            | if self.mesh.is_some() && s.blend == Blend::AlphaClip {
                OPAQUE
            } else {
                0
            }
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
                Orient::None => 0,
                Orient::Velocity => 1,
                Orient::Rotation => 2,
                Orient::Camera => 3,
            };
            [m.positions, m.normals, m.uvs, orient]
        });
        let pose = self.mesh.map_or(MeshPose::default(), |m| m.pose);
        let bits = |v: [f32; 4]| v.map(f32::to_bits);
        let [qx, qy, qz, qw] = bits(pose.rotation.to_array());
        let [sx, sy, sz, _] = bits(pose.scale.extend(0.0).to_array());
        let [ax, ay, az, _] = bits(pose.spin_axis.extend(0.0).to_array());
        let [nx, ny, nz, _] = bits([normal[0], normal[1], normal[2], 0.0]);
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
            s.pivot[0].to_bits(),
            s.pivot[1].to_bits(),
            mesh[0],
            mesh[1],
            mesh[2],
            mesh[3],
            nx,
            ny,
            nz,
            self.params,
            qx,
            qy,
            qz,
            qw,
            sx,
            sy,
            sz,
            0,
            ax,
            ay,
            az,
            0,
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
/// `sparx_sprite_vs` places them: `size` wide and high with its `pivot` (texture coordinates, v
/// down) on `center`; facing the camera (whose right and up are `camera`) turned by `rotation`,
/// with its height along `velocity` or a fixed axis and its width across the view from `eye`
/// (facing the camera where that is degenerate), or fixed by a custom up and normal, turned by
/// `rotation` in its plane.
pub fn sprite_corners(
    (center, size, rotation): (Vec3, [f32; 2], f32),
    (facing, pivot): (Facing, [f32; 2]),
    velocity: Vec3,
    (eye, camera): (Vec3, [Vec3; 2]),
) -> [Vec3; 4] {
    let (along, to_eye) = match facing {
        Facing::Camera => (Vec3::ZERO, eye - center),
        Facing::Velocity => (velocity, eye - center),
        Facing::Axis(a) => (Vec3::from_array(a), eye - center),
        Facing::Custom { up, normal } => (Vec3::from_array(up), Vec3::from_array(normal)),
    };
    let across = along.cross(to_eye);
    let degenerate = along.length_squared() < 1e-12
        || across.length_squared() < 1e-12 * along.length_squared() * to_eye.length_squared();
    let (right, up) = match facing {
        Facing::Camera => turned(camera, rotation),
        _ if degenerate => turned(camera, rotation),
        Facing::Custom { .. } => {
            let up = along.normalize();
            let (s, c) = rotation.sin_cos();
            let right = up.cross(to_eye).normalize();
            (right * c + up * s, up * c - right * s)
        }
        _ => {
            let up = along.normalize();
            (up.cross(to_eye).normalize(), up)
        }
    };
    let [px, py] = [pivot[0], 1.0 - pivot[1]];
    [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
        .map(|(u, v)| center + right * ((u - px) * size[0]) + up * ((v - py) * size[1]))
}

/// A mesh particle's vertex `v` in world space, as `sparx_mesh_vs` places it: scaled by the
/// pose, turned by its rotation, spun by `rotation` about its spin axis (`Rotation` and
/// `Camera`), scaled by `size`, then turned as `orient` says (`Velocity`: +Y along `velocity`;
/// `Camera`: +X, +Y, +Z along the camera's right, up and back, `camera`) about `center`.
pub fn mesh_vertex(
    (center, size, rotation): (Vec3, f32, f32),
    (orient, pose): (Orient, MeshPose),
    velocity: Vec3,
    camera: [Vec3; 3],
    v: Vec3,
) -> Vec3 {
    let spun = match orient {
        Orient::Rotation | Orient::Camera => Quat::from_axis_angle(pose.spin_axis, rotation),
        Orient::None | Orient::Velocity => Quat::IDENTITY,
    };
    let local = spun * (pose.rotation * (v * pose.scale)) * size;
    let turned = match orient {
        Orient::Velocity if velocity.length_squared() > 1e-12 => {
            Quat::from_rotation_arc(Vec3::Y, velocity.normalize()) * local
        }
        Orient::Camera => camera[0] * local.x + camera[1] * local.y + camera[2] * local.z,
        _ => local,
    };
    center + turned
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
    made: std::collections::BTreeMap<(u8, u8, bool, Option<String>), Pipeline>,
    mesh_vs: Option<concordia_rhi::ShaderSource>,
    meshes: std::collections::BTreeMap<(u8, u8, bool, Option<String>), Pipeline>,
}

/// A material's graph compiled into the particles' fragment stage (M21 21.47): its shape's name
/// and the stage.
#[derive(Clone, Debug)]
pub(crate) struct ShadedFragment {
    /// The graph's shape name (its code's hash).
    pub(crate) name: String,
    /// `sparx_sprite_fs` specialized to the graph.
    pub(crate) fragment: concordia_rhi::ShaderSource,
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
    /// A `shaded` material runs its graph in the fragment stage.
    pub(crate) fn get(
        &mut self,
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
        (blend, counts): (Blend, bool),
        samples: SampleCount,
        shaded: Option<&ShadedFragment>,
    ) -> Result<Pipeline, RenderError> {
        let key = (
            blend as u8,
            samples.get(),
            counts,
            shaded.map(|s| s.name.clone()),
        );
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
        let fragment = shaded.map_or(fragment, |s| s.fragment.clone());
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

    /// The pipeline drawing mesh particles, back faces culled: `AlphaClip` ones opaque (depth
    /// tested and written, every target written), blended ones as sprites blend (depth tested,
    /// never written, colour only; M21 21.75); in an overdraw view every mesh adds, untested.
    pub(crate) fn mesh(
        &mut self,
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
        (blend, counts, samples): (Blend, bool, SampleCount),
        shaded: Option<&ShadedFragment>,
    ) -> Result<Pipeline, RenderError> {
        let key = (
            blend as u8,
            samples.get(),
            counts,
            shaded.map(|s| s.name.clone()),
        );
        if let Some(p) = self.meshes.get(&key) {
            return Ok(*p);
        }
        // The fragment stage is the sprites'.
        self.get(device, compiler, (Blend::AlphaClip, false), samples, None)?;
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
        let fragment = shaded.map_or(fragment, |s| s.fragment.clone());
        let opaque = blend == Blend::AlphaClip && !counts;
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
                write: opaque,
            }),
            samples,
            cull: CullMode::Back,
            blend: match (blend, counts) {
                (_, true) | (Blend::Additive, _) => BlendMode::Additive,
                (Blend::PremultipliedAlpha, _) => BlendMode::PremultipliedAlpha,
                (Blend::AlphaClip, _) => BlendMode::Opaque,
            },
            color_writes: match opaque {
                true => ColorWrites::ALL,
                false => ColorWrites::only(&[0])?,
            },
            label: format!(
                "sparx meshes {blend:?} x{}{}",
                samples.get(),
                if counts { " overdraw" } else { "" }
            ),
        })?;
        self.meshes.insert(key, pipeline);
        Ok(pipeline)
    }
}
