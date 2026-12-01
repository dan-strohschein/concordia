//! `texture`: samples 2D texture assets through the bindless table (ADR-0068). A module whose
//! descriptor names `texture` takes a texture as a `Texture("asset:<id>")` argument to a `U32`
//! parameter: the argument becomes the texture's slot, which the module passes to
//! `sparx_texture_sample`.

use super::{
    DataInterface, EmitterResources, FrameInputs, InterfaceBinding, InterfaceError,
    InterfaceMirror, InterfaceParam, ResourceRef, mirror_any,
};

const API: &str = include_str!("slang/texture.slang");

/// A texture's texels on the CPU (the mirror's copy).
#[derive(Debug, Clone, PartialEq)]
pub struct CpuImage {
    /// Width in texels.
    pub width: u32,
    /// Height in texels.
    pub height: u32,
    /// RGBA texels, row-major from the top.
    pub texels: Vec<[f32; 4]>,
}

impl CpuImage {
    /// Bilinear sampling with a repeat wrap at texel centres (the GPU's linear repeat sampler).
    pub fn sample(&self, uv: [f32; 2]) -> [f32; 4] {
        let (w, h) = (self.width as i64, self.height as i64);
        let x = uv[0] * self.width as f32 - 0.5;
        let y = uv[1] * self.height as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |i: i64, j: i64| self.texels[(j.rem_euclid(h) * w + i.rem_euclid(w)) as usize];
        let (i, j) = (x0 as i64, y0 as i64);
        let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
        [0, 1, 2, 3].map(|k| {
            let top = a[k] + (b[k] - a[k]) * fx;
            let bottom = c[k] + (d[k] - c[k]) * fx;
            top + (bottom - top) * fy
        })
    }
}

/// The `texture` interface.
#[derive(Debug, Clone, Copy, Default)]
pub struct TextureInterface;

impl TextureInterface {
    /// Its name.
    pub const NAME: &'static str = "texture";
}

impl DataInterface for TextureInterface {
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
        vec![InterfaceParam {
            name: "sparx_texture_sample".to_owned(),
            signature: "float4 sparx_texture_sample(SparxCtx ctx, uint texture, float2 uv)"
                .to_owned(),
            doc: "A texture argument's texels at `uv`, bilinear and repeating (pass the `U32` \
                  parameter the `Texture(..)` argument fills)."
                .to_owned(),
        }]
    }

    fn bind(&self, inputs: &FrameInputs) -> Result<InterfaceBinding, InterfaceError> {
        let textures = EmitterResources::of(inputs.emitter(Self::NAME)?).textures;
        let mut b = InterfaceBinding::default();
        b.word(textures.len() as u32);
        for t in textures {
            b.resource(ResourceRef::Texture(t));
        }
        Ok(b)
    }

    fn cpu_mirror(&self, inputs: &FrameInputs) -> Result<Box<dyn InterfaceMirror>, InterfaceError> {
        let textures = EmitterResources::of(inputs.emitter(Self::NAME)?).textures;
        let images = textures
            .iter()
            .map(|t| {
                let image = inputs.frame.textures.get(t).cloned().ok_or_else(|| {
                    InterfaceError::Missing {
                        interface: Self::NAME.to_owned(),
                        what: format!("CPU texels of `{t}` (the mirror needs them)"),
                    }
                })?;
                let n = (image.width as usize) * (image.height as usize);
                match n > 0 && image.texels.len() == n {
                    true => Ok(image),
                    false => Err(InterfaceError::Invalid {
                        interface: Self::NAME.to_owned(),
                        reason: format!("`{t}`'s CPU texels don't match its size"),
                    }),
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Box::new(TextureMirror { images }))
    }
}

/// The CPU mirror of `texture`.
#[derive(Debug, Clone, PartialEq)]
pub struct TextureMirror {
    /// The emitter's textures, in slot order.
    pub images: Vec<CpuImage>,
}

mirror_any!(TextureMirror);

impl TextureMirror {
    /// `sparx_texture_sample`.
    pub fn sample(&self, texture: u32, uv: [f32; 2]) -> [f32; 4] {
        self.images
            .get(texture as usize)
            .map_or([0.0; 4], |i| i.sample(uv))
    }
}
