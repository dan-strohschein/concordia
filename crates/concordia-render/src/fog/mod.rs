//! Height and volumetric fog (M9 9.8a2): a froxel volume over the camera's view, lit by the sun and
//! the clustered lights through their shadows, integrated front to back and applied to what the
//! forward pass draws (`fog_volume.slang`). The medium is the world's `Fog` component; how it is
//! rendered is `[render.fog]` (`FogSettings`) and `render.set_fog`. The same froxel grid holds the
//! lighting volume (M9 9.8b1), fed from GI's radiance cache, for fog and translucent surfaces.

mod api;
mod froxel;
pub(crate) mod media;
mod volume;

pub use api::{RenderSetFog, RenderSetFogParams, RenderSetFogResult};
pub use concordia_render_types::settings::{FogSettings, MAX_FOG_GRID as MAX_GRID};
pub(crate) use froxel::FroxelCamera;
pub use froxel::{depth_at, depth_coord};
pub(crate) use media::{MediaVolume, media_kernel, volume_rows};
pub(crate) use volume::{FogFrame, FogVolume, VolumeJob};
