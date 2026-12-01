//! `scene_sdf` (V7): M9 9.2's global signed distance field clipmap, so particles collide with
//! geometry outside the view (`collide_sdf`). Its Slang API imports `clipmap.slang` (in
//! `concordia-render/shaders`) and samples through `clip_distance_at` and `clip_normal`: one
//! sampling path, the one Photon traces with. It requires the clipmap
//! ([`Requirement::SdfClipmap`]); without it validation names the requirement and suggests
//! `scene_depth`.

use super::{
    DataInterface, FrameInputs, InterfaceBinding, InterfaceError, InterfaceMirror, InterfaceParam,
    Requirement, ResourceRef, mirror_any,
};

const API: &str = include_str!("slang/scene_sdf.slang");

/// The distance the API returns beyond the clipmap (`SPARX_SDF_FAR`).
pub const SDF_FAR: f32 = 1.0e9;

/// One clipmap level as `clipmap.slang`'s `ClipLevel` describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct SdfClipLevel {
    /// Metres per voxel.
    pub voxel: f32,
    /// Voxels along each side of the (toroidal) texture.
    pub res: u32,
    /// The distance values are truncated to.
    pub trunc: f32,
    /// The level's bounds' min.
    pub lo: [f32; 3],
    /// Their max.
    pub hi: [f32; 3],
    /// The texture's values (`res³`, x fastest), for the CPU mirror only.
    pub cpu: Option<Vec<f32>>,
}

/// The clipmap this frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SdfClipmapInputs {
    /// Levels, finest first.
    pub levels: Vec<SdfClipLevel>,
}

impl SdfClipmapInputs {
    /// The levels' parameter rows as `clip_level` reads them (three `uint4` per level), given each
    /// level's 3D texture index (the renderer's clipmap writes its own; tests use this).
    pub fn level_rows(&self, textures: &[u32]) -> Vec<u32> {
        let mut out = Vec::new();
        for (l, tex) in self.levels.iter().zip(textures) {
            out.extend([l.voxel.to_bits(), l.res, l.trunc.to_bits(), *tex]);
            out.extend(l.lo.map(f32::to_bits));
            out.push(0);
            out.extend(l.hi.map(f32::to_bits));
            out.push(0);
        }
        out
    }
}

/// The `scene_sdf` interface.
#[derive(Debug, Clone, Copy, Default)]
pub struct SceneSdfInterface;

impl SceneSdfInterface {
    /// Its name.
    pub const NAME: &'static str = "scene_sdf";

    fn inputs<'a>(&self, inputs: &FrameInputs<'a>) -> Result<&'a SdfClipmapInputs, InterfaceError> {
        inputs.frame.sdf.as_ref().ok_or(InterfaceError::Unmet {
            interface: Self::NAME.to_owned(),
            requirement: Requirement::SdfClipmap,
        })
    }
}

impl DataInterface for SceneSdfInterface {
    fn name(&self) -> &str {
        Self::NAME
    }

    fn version(&self) -> u32 {
        1
    }

    fn slang_api(&self) -> String {
        API.to_owned()
    }

    fn params(&self) -> Vec<InterfaceParam> {
        vec![
            InterfaceParam {
                name: "sparx_sdf_distance".to_owned(),
                signature: "float sparx_sdf_distance(SparxCtx ctx, float3 p)".to_owned(),
                doc: "The signed distance to the scene at a world point (1e9 beyond the clipmap)."
                    .to_owned(),
            },
            InterfaceParam {
                name: "sparx_sdf_gradient".to_owned(),
                signature: "float3 sparx_sdf_gradient(SparxCtx ctx, float3 p)".to_owned(),
                doc: "The distance's unit gradient (the surface normal) near a world point."
                    .to_owned(),
            },
        ]
    }

    fn requirements(&self) -> Vec<Requirement> {
        vec![Requirement::SdfClipmap]
    }

    fn fallback(&self) -> Option<&str> {
        Some("scene_depth")
    }

    fn bind(&self, inputs: &FrameInputs) -> Result<InterfaceBinding, InterfaceError> {
        let sdf = self.inputs(inputs)?;
        let mut b = InterfaceBinding::default();
        b.resource(ResourceRef::SdfClipmap)
            .word(sdf.levels.len() as u32);
        Ok(b)
    }

    fn cpu_mirror(&self, inputs: &FrameInputs) -> Result<Box<dyn InterfaceMirror>, InterfaceError> {
        let sdf = self.inputs(inputs)?;
        let mut levels = Vec::new();
        for l in &sdf.levels {
            let values = l.cpu.clone().ok_or_else(|| InterfaceError::Missing {
                interface: Self::NAME.to_owned(),
                what: "CPU clipmap values (the mirror needs them)".to_owned(),
            })?;
            let n = l.res as usize;
            if n == 0 || values.len() != n * n * n || l.voxel <= 0.0 {
                return Err(InterfaceError::Invalid {
                    interface: Self::NAME.to_owned(),
                    reason: "a clipmap level's values don't match its resolution".to_owned(),
                });
            }
            levels.push((l.clone(), values));
        }
        Ok(Box::new(SceneSdfMirror { levels }))
    }
}

/// The CPU mirror of `scene_sdf`: `clipmap.slang`'s sampling (trilinear, wrapped) in `f32`.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneSdfMirror {
    levels: Vec<(SdfClipLevel, Vec<f32>)>,
}

mirror_any!(SceneSdfMirror);

fn holds(l: &SdfClipLevel, p: [f32; 3]) -> bool {
    (0..3).all(|k| p[k] >= l.lo[k] && p[k] <= l.hi[k])
}

impl SceneSdfMirror {
    fn texel(level: &(SdfClipLevel, Vec<f32>), i: [i64; 3]) -> f32 {
        let n = i64::from(level.0.res);
        let w = i.map(|c| c.rem_euclid(n) as usize);
        let n = n as usize;
        level.1[(w[2] * n + w[1]) * n + w[0]]
    }

    /// `clip_distance` on one level (trilinear with a repeat wrap at voxel centres).
    fn level_distance(level: &(SdfClipLevel, Vec<f32>), p: [f32; 3]) -> f32 {
        let t = p.map(|c| c / level.0.voxel - 0.5);
        let i = t.map(|c| c.floor());
        let f = [t[0] - i[0], t[1] - i[1], t[2] - i[2]];
        let i = i.map(|c| c as i64);
        let mut sum = 0.0;
        for corner in 0..8 {
            let o = [corner & 1, (corner >> 1) & 1, (corner >> 2) & 1];
            let w: f32 = (0..3)
                .map(|k| if o[k] == 1 { f[k] } else { 1.0 - f[k] })
                .product();
            sum += w * Self::texel(level, [i[0] + o[0], i[1] + o[1], i[2] + o[2]]);
        }
        sum
    }

    /// `sparx_sdf_distance`.
    pub fn distance(&self, p: [f32; 3]) -> f32 {
        self.levels
            .iter()
            .find(|l| holds(&l.0, p))
            .map_or(SDF_FAR, |l| Self::level_distance(l, p))
    }

    /// `sparx_sdf_gradient` (`clip_normal`).
    pub fn gradient(&self, p: [f32; 3]) -> [f32; 3] {
        let Some(l) = self.levels.iter().find(|l| holds(&l.0, p)) else {
            return [0.0, 1.0, 0.0];
        };
        let h = 0.5 * l.0.voxel;
        let d = |k: usize| {
            let (mut a, mut b) = (p, p);
            a[k] += h;
            b[k] -= h;
            Self::level_distance(l, a) - Self::level_distance(l, b)
        };
        let g = [d(0), d(1), d(2)];
        let len = (g[0] * g[0] + g[1] * g[1] + g[2] * g[2]).sqrt();
        match len > 0.0 {
            true => g.map(|c| c / len),
            false => [0.0, 1.0, 0.0],
        }
    }
}
