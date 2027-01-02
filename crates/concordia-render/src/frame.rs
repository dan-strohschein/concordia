//! Per-frame GPU data: the frame block and instances (all `float4`/`uint4` rows, so Rust and every
//! shader backend agree on the layout); materials are in `material_rows`.

use concordia_core::math::{Mat3, Mat4, Vec3, Vec4};

use crate::cluster::ClusterGrid;
use crate::shadow::{Cascade, CascadeSettings};

/// Push constants for one forward draw (mirrors `DrawPush` in `forward.slang`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrawPush {
    /// Frame block buffer.
    pub frame: u32,
    /// Instance buffer.
    pub instances: u32,
    /// Instance index.
    pub instance: u32,
    /// Material buffer.
    pub materials: u32,
    /// The material's first row in it.
    pub material: u32,
    /// Index stream.
    pub indices: u32,
    /// Position stream.
    pub positions: u32,
    /// Normal stream.
    pub normals: u32,
    /// Tangent stream.
    pub tangents: u32,
    /// UV stream.
    pub uvs: u32,
    /// Joint index stream (`uint4` per vertex; read only by skinned instances).
    pub joints: u32,
    /// Joint weight stream (`float4` per vertex; read only by skinned instances).
    pub weights: u32,
    /// The second UV stream (the first again for a mesh without one; M5 5.0).
    pub uv1s: u32,
    /// Vertex colour stream (`float4` per vertex), or `u32::MAX` for a mesh without one (M21 21.13).
    pub colors: u32,
    /// Custom vertex data stream (`float4` per vertex), or `u32::MAX` (M21 21.50).
    pub custom0: u32,
    /// Custom streams 1–3, or `u32::MAX` (M21 21.56).
    pub custom1: u32,
    /// The third custom stream.
    pub custom2: u32,
    /// The fourth custom stream.
    pub custom3: u32,
    /// 1 for a translucent material's depth pre-pass draw (M21 21.50), else 0.
    pub prepass: u32,
}

concordia_shaders::shader_struct!(DrawPush {
    frame,
    instances,
    instance,
    materials,
    material,
    indices,
    positions,
    normals,
    tangents,
    uvs,
    joints,
    weights,
    uv1s,
    colors,
    custom0,
    custom1,
    custom2,
    custom3,
    prepass
});

impl DrawPush {
    /// Little-endian bytes for `Command::PushConstants`.
    pub fn bytes(&self) -> Vec<u8> {
        [
            self.frame,
            self.instances,
            self.instance,
            self.materials,
            self.material,
            self.indices,
            self.positions,
            self.normals,
            self.tangents,
            self.uvs,
            self.joints,
            self.weights,
            self.uv1s,
            self.colors,
            self.custom0,
            self.custom1,
            self.custom2,
            self.custom3,
            self.prepass,
        ]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect()
    }
}

/// Appends `vectors` as little-endian floats.
pub(crate) fn push_rows(out: &mut Vec<u8>, rows: &[Vec4]) {
    extend_rows(out, rows, |r| r.to_array().map(f32::to_bits));
}

/// Appends `uint4` rows as little-endian words.
pub(crate) fn push_rows_u32(out: &mut Vec<u8>, rows: &[[u32; 4]]) {
    extend_rows(out, rows, |r| *r);
}

/// `uint4` rows as little-endian bytes.
pub(crate) fn row_bytes(rows: &[[u32; 4]]) -> Vec<u8> {
    let mut out = Vec::new();
    push_rows_u32(&mut out, rows);
    out
}

/// Appends each of `rows` as four little-endian words, in whole rows (byte by byte is several
/// times slower over a crowd's tables).
fn extend_rows<T>(out: &mut Vec<u8>, rows: &[T], words: impl Fn(&T) -> [u32; 4]) {
    let start = out.len();
    out.resize(start + rows.len() * 16, 0);
    let (to, _) = out[start..].as_chunks_mut::<16>();
    for (to, row) in to.iter_mut().zip(rows) {
        write_row(to, words(row));
    }
}

/// `words` as little-endian bytes.
pub(crate) fn le_row(words: [u32; 4]) -> [u8; 16] {
    let mut out = [0; 16];
    write_row(&mut out, words);
    out
}

/// Writes `words` into `to` as little-endian bytes.
pub(crate) fn write_row(to: &mut [u8; 16], words: [u32; 4]) {
    let (parts, _) = to.as_chunks_mut::<4>();
    for (part, w) in parts.iter_mut().zip(words) {
        *part = w.to_le_bytes();
    }
}

pub(crate) fn columns(m: &Mat4) -> [Vec4; 4] {
    [m.x_axis, m.y_axis, m.z_axis, m.w_axis]
}

/// What the `Frame` block holds.
#[derive(Clone, Copy)]
pub(crate) struct FrameParams<'a> {
    pub(crate) view_proj: Mat4,
    pub(crate) view: Mat4,
    /// The camera's projection (`view_proj` = `projection` · `view`; materials read it).
    pub(crate) projection: Mat4,
    pub(crate) eye: Vec3,
    pub(crate) sun_dir: Vec3,
    /// Sun radiance, already multiplied by exposure.
    pub(crate) sun_radiance: Vec3,
    /// The sun's specular and volumetric shares (M21 21.78; its indirect one is GI's).
    pub(crate) sun_scales: concordia_render_types::LightScales,
    pub(crate) grid: &'a ClusterGrid,
    pub(crate) size: (u32, u32),
    pub(crate) light_count: u32,
    /// Bindless indices: lights, cluster counts, cluster indices, joint palettes.
    pub(crate) buffers: [u32; 4],
    /// Fitted cascades, their settings and shadow-map indices (None: no shadows).
    pub(crate) shadow: Option<(&'a [Cascade], &'a CascadeSettings, [u32; 4])>,
    /// Image-based lighting (None: no environment).
    pub(crate) ibl: Option<IblParams>,
    /// Bindless index of the albedo tables.
    pub(crate) lut: u32,
    /// The view mode's shader number (`ViewMode::shader_index`).
    pub(crate) view_mode: u32,
    /// The camera's exposure (scales emission, which is luminance in nits; ADR-0102).
    pub(crate) exposure: f32,
    /// The camera's clear colour (exposed), behind everything where there is no sky.
    pub(crate) clear: [f32; 3],
    /// The frame's HZB for the `hzb` view: its bindless index and its finest level's width.
    pub(crate) hzb: Option<(u32, u32)>,
    /// The camera's view-projection last frame (motion vectors; `view_proj` without one).
    pub(crate) prev_view_proj: Mat4,
    /// The camera's sub-pixel jitter as a clip-space offset per unit `w` (M4 4.6).
    pub(crate) jitter: [f32; 2],
    /// Added to material textures' mip levels.
    pub(crate) mip_bias: f32,
    /// Simulated seconds, for material shader graphs (ADR-0386).
    pub(crate) time: f32,
    /// Simulated seconds last frame (a World Position Offset's motion vectors; `time` without one;
    /// M21 21.13).
    pub(crate) prev_time: f32,
    /// Virtual shadow maps' bindless indices: depth views, parameters, page table, and the level
    /// count (None: off).
    pub(crate) vsm: Option<[u32; 4]>,
    /// The GI probes' parameter block (bindless; None: GI off; M4 4.8).
    pub(crate) gi: Option<u32>,
    /// The camera prepass's normals target (bindless; None: not drawn; M9 9.0b4).
    pub(crate) prepass_normals: Option<u32>,
    /// The GI technique's screen-space irradiance (bindless, half resolution; M9 9.6a).
    pub(crate) gi_screen: Option<u32>,
    /// Its reflections (bindless, half resolution; M9 9.7a), per lobe in `ReflectionLobe::ALL`
    /// order (M9 9.7c).
    pub(crate) gi_reflection: [Option<u32>; 3],
    /// Its debug view's texture (bindless, half resolution; M9 9.9b).
    pub(crate) gi_view: Option<u32>,
    /// The fog volume's parameter block (bindless; None: no fog; M9 9.8a2).
    pub(crate) fog: Option<u32>,
    /// The same block when it holds the lighting volume (bindless; None: none; M9 9.8b1).
    pub(crate) volume_light: Option<u32>,
    /// The transmittance layers (M10 10.3).
    pub(crate) layers: LayerRows,
    /// What translucent materials read of the scene (M21 21.15): the scene colour copy and the
    /// opaque depth (bindless; None: not made this frame).
    pub(crate) scene: SceneTextures,
    /// Decals' bindless rows, cluster counts and indices, and their count (None: none; M21 21.18).
    pub(crate) decals: Option<[u32; 4]>,
    /// The sun's angular radius in radians (CSM penumbrae; M21 21.44).
    pub(crate) sun_angular_radius: f32,
    /// Height fog's rows (`height_fog_rows`; zeros: none; M21 21.44).
    pub(crate) height_fog: [Vec4; 6],
    /// Screen-space AO (radius, intensity, power, horizon; zeros: off; M21 21.99).
    pub(crate) ssao: Vec4,
}

/// The scene reads' textures (M21 21.15): the lit opaque colour copied before the translucent
/// draws, and the camera prepass's opaque depth.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SceneTextures {
    pub(crate) color: Option<u32>,
    pub(crate) depth: Option<u32>,
}

/// The transmittance layers as the shaders find them (M10 10.3): whether the sun has one, the VSM
/// layer's chunk list (bindless), and each cascade's translucent depth and optical depth textures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LayerRows {
    pub(crate) sun: bool,
    pub(crate) vsm: Option<u32>,
    pub(crate) depth: [u32; 4],
    pub(crate) optical: [u32; 4],
}

impl LayerRows {
    /// The three `uint4` rows (`layer`, `layer_depth`, `layer_optical` in `forward.slang`).
    fn words(&self) -> [u32; 12] {
        let mut out = [0; 12];
        out[0] = u32::from(self.sun);
        out[1] = self.vsm.map_or(0, |i| i + 1);
        out[4..8].copy_from_slice(&self.depth);
        out[8..12].copy_from_slice(&self.optical);
        out
    }
}

/// The environment as the shader sees it.
#[derive(Clone, Copy)]
pub(crate) struct IblParams {
    /// The diffuse ambient SH9, exposed (M21 21.44: the ambient light's, intensity applied).
    pub(crate) sh: [[f32; 3]; 9],
    /// Intensity × exposure (the sky drawn behind everything).
    pub(crate) scale: f32,
    pub(crate) skybox: bool,
    pub(crate) levels: [u32; 6],
    /// Reflections' multiplier per channel, exposed (the ambient light's intensity × tint).
    pub(crate) specular: [f32; 3],
    /// A solid background radiance, exposed, drawn instead of the sky (M21 21.44).
    pub(crate) background: Option<[f32; 3]>,
}

/// `Frame` (mirrors `forward.slang`): matrices, eye, sun, cluster depth range, screen, then two
/// `uint4` rows (cluster dims and budget; buffer indices).
pub(crate) fn frame_block(p: &FrameParams<'_>) -> Vec<u8> {
    let (near, far, ortho) = p.grid.depth_range();
    let [dx, dy, dz] = p.grid.settings().dims;
    let mut out = Vec::with_capacity(256);
    push_rows(&mut out, &columns(&p.view_proj));
    push_rows(&mut out, &columns(&p.view));
    push_rows(
        &mut out,
        &[
            p.eye.extend(1.0),
            p.sun_dir.extend(p.sun_scales.specular.max(0.0)),
            p.sun_radiance.extend(p.sun_scales.volumetric.max(0.0)),
            Vec4::new(near, far, if ortho { 1.0 } else { 0.0 }, (far / near).ln()),
            Vec4::new(p.size.0 as f32, p.size.1 as f32, p.light_count as f32, 0.0),
        ],
    );
    let words = [
        dx,
        dy,
        dz,
        p.grid.settings().max_per_cluster,
        p.buffers[0],
        p.buffers[1],
        p.buffers[2],
        p.buffers[3],
    ];
    out.extend(words.iter().flat_map(|w| w.to_le_bytes()));
    shadow_rows(&mut out, p.shadow);
    ibl_rows(&mut out, p);
    let (hzb, hzb_width) = p.hzb.map_or((0, 0), |(index, width)| (index + 1, width));
    let debug = [p.view_mode, p.exposure.to_bits(), hzb, hzb_width];
    out.extend(debug.iter().flat_map(|w| w.to_le_bytes()));
    push_rows(&mut out, &columns(&p.prev_view_proj));
    push_rows(
        &mut out,
        &[Vec4::new(p.jitter[0], p.jitter[1], p.mip_bias, p.time)],
    );
    let vsm = p.vsm.map_or([0; 4], |[views, params, table, levels]| {
        [views + 1, params, table, levels]
    });
    out.extend(vsm.iter().flat_map(|w| w.to_le_bytes()));
    let gi = [
        p.gi.map_or(0, |i| i + 1),
        p.prepass_normals.map_or(0, |i| i + 1),
        p.gi_screen.map_or(0, |i| i + 1),
        p.gi_reflection[0].map_or(0, |i| i + 1),
    ];
    out.extend(gi.iter().flat_map(|w| w.to_le_bytes()));
    // The second closure's and the haze lobe's reflections (M9 9.7c).
    let lobes = [
        p.gi_reflection[1].map_or(0, |i| i + 1),
        p.gi_reflection[2].map_or(0, |i| i + 1),
        0,
        0,
    ];
    out.extend(lobes.iter().flat_map(|w| w.to_le_bytes()));
    // GI's debug view (M9 9.9b), the last row.
    let view = [p.gi_view.map_or(0, |i| i + 1), 0, 0, 0];
    out.extend(view.iter().flat_map(|w| w.to_le_bytes()));
    let fog = [
        p.fog.map_or(0, |i| i + 1),
        p.volume_light.map_or(0, |i| i + 1),
        0,
        0,
    ];
    out.extend(fog.iter().flat_map(|w| w.to_le_bytes()));
    out.extend(p.layers.words().iter().flat_map(|w| w.to_le_bytes()));
    // The clock (M21 21.13).
    push_rows(&mut out, &[Vec4::new(p.prev_time, 0.0, 0.0, 0.0)]);
    // What materials read of the camera: projection, its inverse and the inverse view.
    push_rows(&mut out, &columns(&p.projection));
    push_rows(&mut out, &columns(&p.projection.inverse()));
    push_rows(&mut out, &columns(&p.view.inverse()));
    // The scene reads (M21 21.15), the last row.
    let scene = [
        p.scene.color.map_or(0, |i| i + 1),
        p.scene.depth.map_or(0, |i| i + 1),
        0,
        0,
    ];
    out.extend(scene.iter().flat_map(|w| w.to_le_bytes()));
    // Decals (M21 21.18): rows + 1 (0: none), cluster counts, cluster indices, count.
    let decals = p.decals.map_or([0; 4], |[rows, counts, indices, n]| {
        [rows + 1, counts, indices, n]
    });
    out.extend(decals.iter().flat_map(|w| w.to_le_bytes()));
    lighting_rows(&mut out, p);
    out
}

/// The ambient light's reflections and the background (M21 21.44), the cascades' softness and
/// blending, then height fog's rows.
fn lighting_rows(out: &mut Vec<u8>, p: &FrameParams<'_>) {
    let specular = p.ibl.map_or(Vec3::ZERO, |i| Vec3::from_array(i.specular));
    // No sky: the camera's clear colour, which fog still covers.
    let background = match p.ibl {
        Some(i) if i.skybox && i.background.is_none() => Vec4::ZERO,
        ibl => Vec3::from_array(ibl.and_then(|i| i.background).unwrap_or(p.clear)).extend(1.0),
    };
    // The sun's angular radius, at most 0.2 rad (NaN: a point sun).
    let radius = match p.sun_angular_radius.is_finite() {
        true => p.sun_angular_radius.clamp(0.0, 0.2),
        false => 0.0,
    };
    let soft = p.shadow.map_or(Vec4::ZERO, |(_, s, _)| {
        Vec4::new(s.softness, s.transition, radius.tan(), 0.0)
    });
    push_rows(out, &[specular.extend(0.0), background, soft]);
    push_rows(out, &p.height_fog);
    push_rows(out, &[p.ssao]);
}

/// Height fog as the shaders read it (`height_fog.slang`'s `HeightFogRows`): its light exposed,
/// and `reach` the froxel volume's (0: no volume; the fog starts there). Zeros without one.
pub(crate) fn height_fog_rows(
    fog: Option<&concordia_render_types::HeightFog>,
    exposure: f32,
    reach: f32,
) -> [Vec4; 6] {
    use concordia_render_types::FogFalloff;
    let Some(f) = fog.filter(|f| f.validate().is_ok()) else {
        return [Vec4::ZERO; 6];
    };
    let light = Vec3::from_array(f.inscattering_color) * f.intensity * exposure;
    let sun = Vec3::from_array(f.directional_inscattering) * exposure;
    let (mode, begin, end, curve) = match f.falloff {
        FogFalloff::Exponential => (1.0, 0.0, 1.0, 1.0),
        FogFalloff::Depth { begin, end, curve } => (2.0, begin, end, curve),
    };
    [
        Vec4::new(f.density, f.height_falloff, f.base_height, f.start_distance),
        light.extend(f.max_opacity),
        sun.extend(f.directional_exponent),
        Vec4::new(f.sky_affect, mode, begin, end),
        Vec4::new(curve, reach, f.ground_height, f.ground_density),
        Vec4::new(f.sky_color_blend, f.volumetric_sky_affect, 0.0, 0.0),
    ]
}

/// Inverse view-projection, SH9, IBL parameters and level / table indices (zeros: off).
fn ibl_rows(out: &mut Vec<u8>, p: &FrameParams<'_>) {
    push_rows(out, &columns(&p.view_proj.inverse()));
    let (mut sh, mut params, mut levels) = ([Vec4::ZERO; 9], Vec4::ZERO, [0u32; 6]);
    if let Some(ibl) = &p.ibl {
        sh = ibl.sh.map(|c| Vec4::new(c[0], c[1], c[2], 0.0));
        params = Vec4::new(
            ibl.scale,
            ibl.levels.len() as f32,
            if ibl.skybox { 1.0 } else { 0.0 },
            1.0,
        );
        levels = ibl.levels;
    }
    push_rows(out, &sh);
    push_rows(out, &[params]);
    let words = [
        levels[0], levels[1], levels[2], levels[3], levels[4], levels[5], p.lut, 0,
    ];
    out.extend(words.iter().flat_map(|w| w.to_le_bytes()));
}

/// Cascade matrices, splits, texel sizes, depth ranges, parameters and map indices (zeros: off).
fn shadow_rows(out: &mut Vec<u8>, shadow: Option<(&[Cascade], &CascadeSettings, [u32; 4])>) {
    let mut matrices = [Vec4::ZERO; 16];
    let (mut splits, mut texel, mut depth) = ([0.0f32; 4], [0.0f32; 4], [1.0f32; 4]);
    let (mut params, mut res, mut maps) = (Vec4::ZERO, Vec4::ZERO, [0u32; 4]);
    if let Some((cascades, settings, indices)) = shadow {
        for (i, c) in cascades.iter().take(4).enumerate() {
            matrices[i * 4..i * 4 + 4].copy_from_slice(&columns(&c.view_proj));
            (splits[i], texel[i], depth[i]) = (c.split_far, c.texel_world, c.depth_range);
        }
        params = Vec4::new(
            settings.depth_bias,
            settings.normal_bias,
            settings.pcf.radius() as f32,
            cascades.len().min(4) as f32,
        );
        res = Vec4::new(settings.resolution as f32, 0.0, 0.0, 0.0);
        maps = indices;
    }
    push_rows(out, &matrices);
    push_rows(
        out,
        &[
            Vec4::from_array(splits),
            Vec4::from_array(texel),
            Vec4::from_array(depth),
            params,
            res,
        ],
    );
    out.extend(maps.iter().flat_map(|w| w.to_le_bytes()));
}

/// Bytes of one `Instance` row.
pub(crate) const INSTANCE_BYTES: usize = 224;

/// One `Instance` row (mirrors `forward.slang`).
pub(crate) struct InstanceRow {
    /// World matrix this frame.
    pub(crate) model: Mat4,
    /// World matrix last frame (motion vectors; `model` when it has no last frame).
    pub(crate) previous: Mat4,
    /// First palette matrix, joint count (0: unskinned), LOD code, meshlet mesh row + 1.
    pub(crate) skin: [u32; 4],
    /// First previous palette matrix (skinned) or last frame's garment positions + 1 (motion
    /// vectors; M21 21.110), meshlet visibility base,
    /// dynamic bit | (per-instance block row + 1) << 1 (M21 21.10; 0: none), object random bits.
    pub(crate) motion: [u32; 4],
    /// The instance colour multiplying the vertex colour (M21 21.11; white for other draws),
    /// kept in the normal matrix's unused last column.
    pub(crate) color: Vec4,
}

impl InstanceRow {
    /// The row: model, normal (inverse transpose; its last column the colour), skin, previous
    /// model, motion.
    pub(crate) fn bytes(&self) -> [u8; INSTANCE_BYTES] {
        let mut normal = Mat4::from_mat3(Mat3::from_mat4(self.model).inverse().transpose());
        normal.w_axis = self.color;
        let bits = |m: &Mat4| m.to_cols_array().map(f32::to_bits);
        let (model, normal, previous) = (bits(&self.model), bits(&normal), bits(&self.previous));
        let words: [&[u32]; 5] = [&model, &normal, &self.skin, &previous, &self.motion];
        let mut row = [0; INSTANCE_BYTES];
        let bytes = row.as_chunks_mut::<4>().0.iter_mut();
        for (at, word) in bytes.zip(words.into_iter().flatten()) {
            *at = word.to_le_bytes();
        }
        row
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_core::math::Vec3;

    fn floats(bytes: &[u8]) -> Vec<f32> {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect()
    }

    #[test]
    fn instance_rows_hold_the_previous_model_and_motion_row() {
        let row = InstanceRow {
            model: Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0)),
            previous: Mat4::from_translation(Vec3::new(4.0, 5.0, 6.0)),
            skin: [7, 8, 9, 10],
            motion: [11, 0, 0, 0],
            color: Vec4::new(0.5, 0.25, 1.0, 1.0),
        };
        let out = row.bytes();
        assert_eq!(out.len(), INSTANCE_BYTES);
        assert_eq!(floats(&out[48..60]), [1.0, 2.0, 3.0], "model's translation");
        let words = |at: usize| -> Vec<u32> {
            out[at..at + 16]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c))
                .collect()
        };
        assert_eq!(words(128), [7, 8, 9, 10], "skin");
        assert_eq!(
            floats(&out[144 + 48..144 + 60]),
            [4.0, 5.0, 6.0],
            "previous translation"
        );
        assert_eq!(words(208), [11, 0, 0, 0], "motion");
        assert_eq!(floats(&out[112..128]), [0.5, 0.25, 1.0, 1.0], "colour");
    }

    #[test]
    fn height_fog_rows_expose_its_light_and_mark_its_mode() {
        use concordia_render_types::{FogFalloff, HeightFog};
        assert_eq!(height_fog_rows(None, 1.0, 0.0), [Vec4::ZERO; 6]);
        let bad = HeightFog {
            density: -1.0,
            ..HeightFog::default()
        };
        assert_eq!(
            height_fog_rows(Some(&bad), 1.0, 0.0),
            [Vec4::ZERO; 6],
            "invalid: off"
        );
        let fog = HeightFog {
            density: 0.1,
            height_falloff: 0.3,
            base_height: 2.0,
            start_distance: 5.0,
            inscattering_color: [1.0, 0.5, 0.25],
            intensity: 100.0,
            directional_inscattering: [40.0, 0.0, 0.0],
            directional_exponent: 8.0,
            max_opacity: 0.9,
            sky_affect: 0.5,
            ..HeightFog::default()
        };
        let rows = height_fog_rows(Some(&fog), 0.25, 32.0);
        assert_eq!(rows[0], Vec4::new(0.1, 0.3, 2.0, 5.0));
        assert_eq!(
            rows[1],
            Vec4::new(25.0, 12.5, 6.25, 0.9),
            "× intensity × exposure"
        );
        assert_eq!(rows[2], Vec4::new(10.0, 0.0, 0.0, 8.0));
        assert_eq!(rows[3].x, 0.5);
        assert_eq!(rows[3].y, 1.0, "exponential");
        assert_eq!(rows[4].y, 32.0, "starts at the froxel reach");
        assert_eq!([rows[4].z, rows[4].w], [0.0, 0.0], "no ground layer");
        assert_eq!(
            rows[5],
            Vec4::new(0.0, 1.0, 0.0, 0.0),
            "no sky blend; full sky affect"
        );
        let godot = HeightFog {
            ground_height: 2.0,
            ground_density: 0.05,
            sky_color_blend: 0.15,
            volumetric_sky_affect: 0.5,
            ..fog.clone()
        };
        let rows = height_fog_rows(Some(&godot), 1.0, 0.0);
        assert_eq!([rows[4].z, rows[4].w], [2.0, 0.05], "the ground layer");
        assert_eq!(rows[5], Vec4::new(0.15, 0.5, 0.0, 0.0));
        let depth = HeightFog {
            falloff: FogFalloff::Depth {
                begin: 10.0,
                end: 90.0,
                curve: 2.0,
            },
            ..fog
        };
        let rows = height_fog_rows(Some(&depth), 1.0, 0.0);
        assert_eq!(rows[3], Vec4::new(0.5, 2.0, 10.0, 90.0));
        assert_eq!(rows[4].x, 2.0);
    }
}
