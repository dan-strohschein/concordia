//! Render targets a material draws into (M21 21.49, ADR-0484): Unreal's
//! `UTextureRenderTarget2D` and `UKismetRenderingLibrary::DrawMaterialToRenderTarget`. A script's
//! `DrawMaterial` command runs a `Ui`-domain material over every texel of a transient texture
//! through the play world's [`MaterialPainter`] (the UI module's, the material graph's CPU
//! oracle), and the texels replace the texture's through the ordinary texture update, so every
//! reader (the renderer, other materials' texture parameters) sees it next frame.
//!
//! With a renderer (M21 21.57, ADR-0492) the play world has [`GpuDraws`]: a draw is checked here
//! and queued, and the renderer runs it as a full-screen pass into the target's GPU texture at
//! its next frame, in command order, so targets up to [`MAX_DRAW_SIZE`] ping-pong at frame rate.
//! The CPU copy then keeps the texels it had (GPU draws are never read back).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use concordia_core::transient::TransientId;
use concordia_script_protocol::asset::StampRect;
use concordia_terra::{SimClock, World};

use super::{TransientSession, TransientUpdate};
use crate::AssetRef;
use crate::data::{TextureData, TextureFormat};
use crate::material::{Material, MaterialDomain};
use crate::source::AssetSource;

/// The largest render target side a material is drawn over (on the GPU, or on the CPU without
/// one; the CPU takes seconds over 2048²).
pub const MAX_DRAW_SIZE: u32 = concordia_script_protocol::asset::MAX_RENDER_TARGET_SIZE;

/// The most GPU draws waiting for the renderer; past it the oldest is dropped.
pub const MAX_QUEUED_DRAWS: usize = 256;

/// A material draw the renderer runs on the GPU (M21 21.57).
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialDraw {
    /// The render target (a transient RGBA8 texture).
    pub target: AssetRef,
    /// The `Ui`-domain material drawn over it.
    pub material: AssetRef,
    /// Simulated seconds when it was drawn (the material's `input.time`).
    pub time: f32,
    /// A stamp's rectangle, blended over the target's texels (M21 21.111); `None`: the whole
    /// target, replaced.
    pub stamp: Option<StampRect>,
}

/// The play world's GPU draw queue (a resource the render module inserts at play start): draws
/// go here instead of to the [`Painter`], and the renderer takes them in order.
#[derive(Debug, Clone, Default)]
pub struct GpuDraws(Arc<Mutex<VecDeque<MaterialDraw>>>);

impl GpuDraws {
    /// Queues `draw`, dropping the oldest past [`MAX_QUEUED_DRAWS`].
    pub fn push(&self, draw: MaterialDraw) {
        let mut queue = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if queue.len() >= MAX_QUEUED_DRAWS {
            queue.pop_front();
            tracing::warn!(target: "concordia::assets", "a GPU material draw was dropped: the renderer took none for {MAX_QUEUED_DRAWS} draws");
        }
        queue.push_back(draw);
    }

    /// Takes every queued draw, oldest first.
    pub fn take(&self) -> Vec<MaterialDraw> {
        let mut queue = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        queue.drain(..).collect()
    }
}

/// Whether `material` can draw into a render target of `format`: `Ui`-domain, into RGBA8 or
/// RGBA16F (M21 21.62).
pub fn check_drawable(material: &Material, format: TextureFormat) -> Result<(), String> {
    if material.domain != MaterialDomain::Ui {
        return Err(format!(
            "a render target takes a Ui-domain material, not a {:?} one",
            material.domain
        ));
    }
    match format {
        TextureFormat::Rgba8Srgb | TextureFormat::Rgba8Linear | TextureFormat::Rgba16Float => {
            Ok(())
        }
        other => Err(format!(
            "a material draws into RGBA8 and RGBA16F render targets, not {other:?}"
        )),
    }
}

/// Whether a render target of `size` is drawable: 1..=[`MAX_DRAW_SIZE`] texels a side.
pub fn check_draw_size(size: [u32; 2]) -> Result<(), String> {
    match size.iter().any(|s| *s == 0 || *s > MAX_DRAW_SIZE) {
        true => Err(format!(
            "a material draws over render targets of 1..={MAX_DRAW_SIZE} texels a side, got {}×{}",
            size[0], size[1]
        )),
        false => Ok(()),
    }
}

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

/// What a material draw became.
#[derive(Debug)]
pub(crate) enum Drawn {
    /// Painted on the CPU: the update replacing the target's texels.
    Texels(Box<TransientUpdate>),
    /// Queued for the renderer ([`GpuDraws`]).
    Queued,
}

/// Draws `material` over render target `target` (or stamps it into `stamp`'s rectangle, M21
/// 21.111): queued for the GPU when the world has [`GpuDraws`], else painted by its [`Painter`].
pub(crate) fn draw(
    world: &World,
    (target, stamp): (TransientId, Option<StampRect>),
    material: &str,
    parents: &mut dyn AssetSource,
) -> Result<Drawn, String> {
    let gpu = world.resource::<GpuDraws>();
    let painter = world.resource::<Painter>().cloned();
    if gpu.is_none() && painter.is_none() {
        return Err(
            "drawing a material to a render target needs a renderer or the UI module ([ui])".into(),
        );
    }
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
    let target_size = [texture.width, texture.height];
    check_draw_size(target_size).map_err(|e| format!("{target}: {e}"))?;
    check_drawable(&material, texture.format)?;
    let size = match stamp {
        Some(at) => {
            at.check()?;
            [at.width, at.height]
        }
        None => target_size,
    };
    let time = world.resource::<SimClock>().map_or(0.0, |c| c.time as f32);
    if let Some(gpu) = gpu {
        gpu.push(MaterialDraw {
            target: super::TransientRef::from(target).into(),
            material: reference,
            time,
            stamp,
        });
        return Ok(Drawn::Queued);
    }
    let painter =
        painter.ok_or("drawing a material to a render target needs the UI module ([ui])")?;
    let data = painter
        .0
        .paint(&material, size, texture.format, time, &mut source)?;
    if [data.width, data.height] != size || data.format != texture.format {
        return Err("the painter drew the wrong size or format".to_owned());
    }
    let data = match stamp {
        Some(at) => stamped(texture, &data, at)?,
        None => data,
    };
    Ok(Drawn::Texels(Box::new(TransientUpdate::Texture(data))))
}

/// `target` with `stamp` (painted at `at`'s size) blended over it at `at` (alpha over, in
/// linear colour, as the GPU's premultiplied blend), its other texels kept as they are.
fn stamped(
    target: &TextureData,
    stamp: &TextureData,
    at: StampRect,
) -> Result<TextureData, String> {
    let mut out = target.clone();
    let Some([x0, y0, w, h]) = at.clipped([target.width, target.height]) else {
        return Ok(out);
    };
    let (under, over) = (target.linear_rgba()?, stamp.linear_rgba()?);
    let bpp = target.format.bytes_per_pixel();
    let mut texel = Vec::with_capacity(bpp);
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            let i = (y * target.width + x) as usize;
            let sx = (i64::from(x) - i64::from(at.x)) as usize;
            let sy = (i64::from(y) - i64::from(at.y)) as usize;
            let c = alpha_over(over[sy * at.width as usize + sx], under[i]);
            texel.clear();
            target.format.push_linear(&mut texel, c);
            out.mips[0][i * bpp..(i + 1) * bpp].copy_from_slice(&texel);
        }
    }
    Ok(out)
}

/// Straight-alpha `src` over `dst`: colour by `src`'s alpha, alpha accumulated.
fn alpha_over(src: [f32; 4], dst: [f32; 4]) -> [f32; 4] {
    let a = src[3].clamp(0.0, 1.0);
    let mix = |s: f32, d: f32| s * a + d * (1.0 - a);
    [
        mix(src[0], dst[0]),
        mix(src[1], dst[1]),
        mix(src[2], dst[2]),
        a + dst[3] * (1.0 - a),
    ]
}
