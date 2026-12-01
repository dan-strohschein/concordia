//! `scene_depth`: last frame's depth and view-projection, for screen-space collision
//! (`collide_depth`). Particles off screen (or behind the camera) see nothing: they don't
//! collide, by design (ADR-0243 item 4).

use concordia_core::math::{Mat4, Vec3};

use super::{
    DataInterface, FrameInputs, InterfaceBinding, InterfaceError, InterfaceMirror, InterfaceParam,
    ResourceRef, mirror_any,
};

const API: &str = include_str!("slang/scene_depth.slang");

/// A depth image's texels on the CPU (the mirror's copy of the depth texture).
#[derive(Debug, Clone, PartialEq)]
pub struct DepthImage {
    /// Width in texels.
    pub width: u32,
    /// Height in texels.
    pub height: u32,
    /// Depths, row-major from the top.
    pub texels: Vec<f32>,
}

/// Last frame's depth view.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneDepthInputs {
    /// The depth image's width.
    pub width: u32,
    /// Its height.
    pub height: u32,
    /// The view-projection it was rendered with.
    pub view_proj: Mat4,
    /// The camera's world position.
    pub camera: [f32; 3],
    /// The texels, for the CPU mirror only.
    pub cpu: Option<DepthImage>,
}

/// The `scene_depth` interface.
#[derive(Debug, Clone, Copy, Default)]
pub struct SceneDepthInterface;

impl SceneDepthInterface {
    /// Its name.
    pub const NAME: &'static str = "scene_depth";
}

/// A matrix's rows, row-major (16 words).
fn rows(m: &Mat4) -> [f32; 16] {
    m.transpose().to_cols_array()
}

impl DataInterface for SceneDepthInterface {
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
        let p = |name: &str, signature: &str, doc: &str| InterfaceParam {
            name: name.to_owned(),
            signature: signature.to_owned(),
            doc: doc.to_owned(),
        };
        vec![
            p(
                "sparx_depth_project",
                "bool sparx_depth_project(SparxCtx ctx, float3 p, out float2 uv, out float z)",
                "Projects a world point into last frame's depth image; false off screen.",
            ),
            p(
                "sparx_depth_texel",
                "uint2 sparx_depth_texel(SparxCtx ctx, float2 uv)",
                "The texel holding texture coordinates `uv`.",
            ),
            p(
                "sparx_depth_surface",
                "float3 sparx_depth_surface(SparxCtx ctx, uint2 px)",
                "The world point last frame's depth stores at a texel's centre.",
            ),
            p(
                "sparx_depth_normal",
                "float3 sparx_depth_normal(SparxCtx ctx, uint2 px)",
                "The surface normal at a texel, from its neighbours, facing the camera.",
            ),
            p(
                "sparx_depth_camera",
                "float3 sparx_depth_camera(SparxCtx ctx)",
                "The camera's world position last frame.",
            ),
        ]
    }

    fn bind(&self, inputs: &FrameInputs) -> Result<InterfaceBinding, InterfaceError> {
        let d = self.inputs(inputs)?;
        let mut b = InterfaceBinding::default();
        b.resource(ResourceRef::SceneDepth)
            .word(d.width)
            .word(d.height)
            .floats(&rows(&d.view_proj))
            .floats(&rows(&d.view_proj.inverse()))
            .floats(&d.camera);
        Ok(b)
    }

    fn cpu_mirror(&self, inputs: &FrameInputs) -> Result<Box<dyn InterfaceMirror>, InterfaceError> {
        let d = self.inputs(inputs)?;
        let image = d.cpu.clone().ok_or_else(|| InterfaceError::Missing {
            interface: Self::NAME.to_owned(),
            what: "CPU depth texels (the mirror needs them)".to_owned(),
        })?;
        if image.texels.len() != (image.width as usize) * (image.height as usize)
            || (image.width, image.height) != (d.width, d.height)
        {
            return Err(InterfaceError::Invalid {
                interface: Self::NAME.to_owned(),
                reason: "the CPU depth image doesn't match the view's size".to_owned(),
            });
        }
        Ok(Box::new(SceneDepthMirror {
            view_proj: rows(&d.view_proj),
            inverse: rows(&d.view_proj.inverse()),
            camera: d.camera,
            image,
        }))
    }
}

impl SceneDepthInterface {
    fn inputs<'a>(&self, inputs: &FrameInputs<'a>) -> Result<&'a SceneDepthInputs, InterfaceError> {
        let d = inputs
            .frame
            .depth
            .as_ref()
            .ok_or_else(|| InterfaceError::Missing {
                interface: Self::NAME.to_owned(),
                what: "depth image (none before the first frame)".to_owned(),
            })?;
        if d.width == 0 || d.height == 0 {
            return Err(InterfaceError::Invalid {
                interface: Self::NAME.to_owned(),
                reason: "the depth image is empty".to_owned(),
            });
        }
        Ok(d)
    }
}

/// The CPU mirror of `scene_depth`: the Slang API's math in `f32`.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneDepthMirror {
    view_proj: [f32; 16],
    inverse: [f32; 16],
    camera: [f32; 3],
    image: DepthImage,
}

mirror_any!(SceneDepthMirror);

fn mul(m: &[f32; 16], q: [f32; 4]) -> [f32; 4] {
    [0, 1, 2, 3].map(|r| {
        let row = &m[r * 4..r * 4 + 4];
        row[0] * q[0] + row[1] * q[1] + row[2] * q[2] + row[3] * q[3]
    })
}

impl SceneDepthMirror {
    /// `sparx_depth_camera`.
    pub fn camera(&self) -> [f32; 3] {
        self.camera
    }

    /// `sparx_depth_project`: `Some((uv, z))` on screen.
    pub fn project(&self, p: [f32; 3]) -> Option<([f32; 2], f32)> {
        let c = mul(&self.view_proj, [p[0], p[1], p[2], 1.0]);
        if c[3] <= 0.0 {
            return None;
        }
        let n = [c[0] / c[3], c[1] / c[3], c[2] / c[3]];
        let uv = [n[0] * 0.5 + 0.5, 0.5 - n[1] * 0.5];
        let on = uv.iter().all(|u| (0.0..1.0).contains(u));
        on.then_some((uv, n[2]))
    }

    /// `sparx_depth_texel`.
    pub fn texel(&self, uv: [f32; 2]) -> [u32; 2] {
        let size = [self.image.width, self.image.height];
        [0, 1].map(|k| ((uv[k].max(0.0) * size[k] as f32) as u32).min(size[k] - 1))
    }

    /// `sparx_depth_at`.
    pub fn depth_at(&self, px: [u32; 2]) -> f32 {
        self.image.texels[(px[1] * self.image.width + px[0]) as usize]
    }

    /// `sparx_depth_world`.
    pub fn world(&self, uv: [f32; 2], z: f32) -> [f32; 3] {
        let w = mul(
            &self.inverse,
            [uv[0] * 2.0 - 1.0, 1.0 - uv[1] * 2.0, z, 1.0],
        );
        [w[0] / w[3], w[1] / w[3], w[2] / w[3]]
    }

    /// `sparx_depth_surface`.
    pub fn surface(&self, px: [u32; 2]) -> [f32; 3] {
        let uv = [
            (px[0] as f32 + 0.5) / self.image.width as f32,
            (px[1] as f32 + 0.5) / self.image.height as f32,
        ];
        self.world(uv, self.depth_at(px))
    }

    /// `sparx_depth_normal`.
    pub fn normal(&self, px: [u32; 2]) -> [f32; 3] {
        let hi = [self.image.width - 1, self.image.height - 1];
        let l = [px[0].saturating_sub(1), px[1]];
        let r = [(px[0] + 1).min(hi[0]), px[1]];
        let u = [px[0], px[1].saturating_sub(1)];
        let d = [px[0], (px[1] + 1).min(hi[1])];
        let v = |p: [u32; 2]| Vec3::from(self.surface(p));
        let n = (v(r) - v(l)).cross(v(d) - v(u));
        let len = n.length();
        if len <= 0.0 {
            return [0.0, 1.0, 0.0];
        }
        let n = n / len;
        let s = v(px);
        match n.dot(Vec3::from(self.camera) - s) < 0.0 {
            true => (-n).to_array(),
            false => n.to_array(),
        }
    }
}
