//! Render targets a material draws into (M21 21.49, ADR-0484): Unreal's
//! `UTextureRenderTarget2D` and `UKismetRenderingLibrary::DrawMaterialToRenderTarget`. A script's
//! `DrawMaterial` command runs a `Ui`-domain material over every texel of a transient texture
//! through the play world's [`MaterialPainter`] (the UI module's, the material graph's CPU
//! oracle), and the texels replace the texture's through the ordinary texture update, so every
//! reader (the renderer, other materials' texture parameters) sees it next frame.

use std::sync::Arc;

use concordia_core::transient::TransientId;
use concordia_terra::{SimClock, World};

use super::{TransientSession, TransientUpdate};
use crate::AssetRef;
use crate::data::{TextureData, TextureFormat};
use crate::material::Material;
use crate::source::AssetSource;

/// The largest render target side a material is drawn over on the CPU.
pub const MAX_DRAW_SIZE: u32 = 512;

/// Draws a material over a whole texture.
pub trait MaterialPainter: Send + Sync {
    /// `material` over `size` texels in `format` at simulated `time`, reading the textures it
    /// samples from `textures`.
    fn paint(
        &self,
        material: &Material,
        size: [u32; 2],
        format: TextureFormat,
        time: f32,
        textures: &mut dyn AssetSource,
    ) -> Result<TextureData, String>;
}

/// The play world's material painter (a resource a module with one inserts at play start).
#[derive(Clone)]
pub struct Painter(pub Arc<dyn MaterialPainter>);

impl std::fmt::Debug for Painter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Painter")
    }
}

/// The texels `material` draws over render target `target`, as the update replacing them.
pub(crate) fn draw_update(
    world: &World,
    target: TransientId,
    material: &str,
    parents: &mut dyn AssetSource,
) -> Result<TransientUpdate, String> {
    let painter = world
        .resource::<Painter>()
        .cloned()
        .ok_or("drawing a material to a render target needs the UI module ([ui])")?;
    let session = world
        .resource::<TransientSession>()
        .ok_or("drawing needs a play world")?;
    let reference: AssetRef = material.parse().map_err(|e| format!("{material}: {e}"))?;
    let mut source = session.assets.over(parents);
    let material = source.material(&reference)?;
    let texture = session
        .assets
        .texture_of(target)
        .map_err(|e| e.to_string())?;
    let size = [texture.width, texture.height];
    if size.iter().any(|s| *s > MAX_DRAW_SIZE) {
        return Err(format!(
            "{target} is {}×{}; a material draws over render targets of at most {MAX_DRAW_SIZE}² texels",
            size[0], size[1]
        ));
    }
    let time = world.resource::<SimClock>().map_or(0.0, |c| c.time as f32);
    let data = painter
        .0
        .paint(&material, size, texture.format, time, &mut source)?;
    match [data.width, data.height] == size && data.format == texture.format {
        true => Ok(TransientUpdate::Texture(data)),
        false => Err("the painter drew the wrong size or format".to_owned()),
    }
}
