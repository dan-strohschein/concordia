//! GPU side of image-based lighting: the BRDF table and per-environment prefiltered levels and SH.

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_rhi::{Device, Texture};

use crate::RenderError;
use crate::assets::AssetSource;
use crate::gpu::Uploads;
use crate::ibl::{
    Equirect, PREFILTER_SAMPLES, SPECULAR_LEVELS, albedo_table, prefilter, sh9_irradiance,
    sh9_irradiance_where, to_texture,
};

/// One environment on the GPU.
pub(crate) struct GpuEnvironment {
    /// Prefiltered specular levels (texture, bindless index), roughness 0 → 1.
    pub(crate) levels: Vec<(Texture, u32)>,
    /// SH9 irradiance.
    pub(crate) sh: [[f32; 3]; 9],
    /// SH9 irradiance of the upper hemisphere alone (a solid lower hemisphere's sky; M21 21.44).
    pub(crate) upper: [[f32; 3]; 9],
}

/// What an environment is made from: an equirect map, or a capture of a sky material (M21 21.17)
/// named by the hash of its material and inputs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum EnvKey {
    /// An imported equirect texture.
    Map(AssetRef),
    /// A sky material captured with these inputs (`sky::SkyCapture::key`).
    Sky([u8; 32]),
}

/// The CPU work making an environment's radiance (run on a background thread).
pub(crate) type EnvSource = Box<dyn FnOnce() -> Result<Equirect, String> + Send>;

/// The albedo tables plus environments by source (built on first use, reused across frames).
#[derive(Default)]
pub(crate) struct EnvironmentCache {
    lut: Option<(Texture, u32)>,
    envs: BTreeMap<EnvKey, GpuEnvironment>,
    /// Environments being made and prefiltered on background threads.
    pending: BTreeMap<EnvKey, std::thread::JoinHandle<Prefiltered>>,
}

/// SH9 irradiance (whole sky, upper hemisphere) and the prefiltered specular levels, or why the
/// map is unusable.
type Prefiltered = Result<
    (
        [[f32; 3]; 9],
        [[f32; 3]; 9],
        Vec<concordia_assets::TextureData>,
    ),
    String,
>;

/// The CPU half of an environment: SH9 (whole and upper hemisphere) and GGX-prefiltered levels.
fn prefiltered(source: &Equirect) -> Prefiltered {
    let sh = sh9_irradiance(source);
    let upper = sh9_irradiance_where(source, |d| d.y >= 0.0);
    let levels = prefilter(source, SPECULAR_LEVELS, PREFILTER_SAMPLES)
        .iter()
        .map(to_texture)
        .collect();
    Ok((sh, upper, levels))
}

/// An environment's SH9 irradiance (whole sky and upper hemisphere) and its first six specular
/// levels' bindless indices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EnvLighting {
    pub(crate) sh: [[f32; 3]; 9],
    pub(crate) upper: [[f32; 3]; 9],
    pub(crate) levels: [u32; 6],
}

impl GpuEnvironment {
    /// Its SH9 irradiance and the first six specular levels' bindless indices (the frame block's).
    pub(crate) fn lighting(&self) -> EnvLighting {
        let mut levels = [0u32; 6];
        self.levels
            .iter()
            .take(6)
            .enumerate()
            .for_each(|(i, (_, index))| levels[i] = *index);
        EnvLighting {
            sh: self.sh,
            upper: self.upper,
            levels,
        }
    }
}

impl EnvironmentCache {
    /// Bindless index of the albedo tables (split sum, direct lobe, sheen), uploaded on first use:
    /// every lit material reads them, with or without an environment.
    pub(crate) fn tables(
        &mut self,
        device: &dyn Device,
        up: &mut Uploads,
    ) -> Result<u32, RenderError> {
        if let Some((_, index)) = self.lut {
            return Ok(index);
        }
        let lut = up.texture(device, &albedo_table(), "albedo tables")?;
        let index = device.texture_index(lut)?.0;
        self.lut = Some((lut, index));
        Ok(index)
    }

    /// The environment for `map` (an equirect texture `assets` holds); see [`Self::ensure_with`].
    pub(crate) fn ensure(
        &mut self,
        device: &dyn Device,
        up: &mut Uploads,
        assets: &mut dyn AssetSource,
        map: &AssetRef,
        wait: bool,
    ) -> Result<Option<&GpuEnvironment>, RenderError> {
        let key = EnvKey::Map(map.clone());
        self.ensure_with(device, up, &key, wait, &mut || {
            let texture = assets.texture(map).map_err(|message| RenderError::Asset {
                reference: map.to_string(),
                message,
            })?;
            let source: EnvSource = Box::new(move || Equirect::from_texture(&texture));
            Ok(source)
        })
    }

    /// The environment for `key`. On first use `start` gives the work making its radiance, which
    /// runs with prefiltering on a background thread: with `wait` this blocks until done;
    /// otherwise it returns `None` until a later call finds it ready.
    pub(crate) fn ensure_with(
        &mut self,
        device: &dyn Device,
        up: &mut Uploads,
        key: &EnvKey,
        wait: bool,
        start: &mut dyn FnMut() -> Result<EnvSource, RenderError>,
    ) -> Result<Option<&GpuEnvironment>, RenderError> {
        if !self.envs.contains_key(key) {
            let fail = |message: String| RenderError::Asset {
                reference: format!("{key:?}"),
                message,
            };
            if !self.pending.contains_key(key) {
                let source = start()?;
                let job = std::thread::Builder::new()
                    .name("concordia-ibl".into())
                    .spawn(move || prefiltered(&source()?))
                    .map_err(|e| fail(e.to_string()))?;
                self.pending.insert(key.clone(), job);
            }
            if !wait && !self.pending[key].is_finished() {
                return Ok(None);
            }
            let Some(job) = self.pending.remove(key) else {
                return Ok(None);
            };
            let (sh, upper, textures) = job
                .join()
                .map_err(|_| fail("prefiltering panicked".into()))?
                .map_err(fail)?;
            let mut levels = Vec::with_capacity(textures.len());
            for (i, level) in textures.iter().enumerate() {
                let t = up.texture(device, level, &format!("{key:?} specular {i}"))?;
                levels.push((t, device.texture_index(t)?.0));
            }
            self.envs
                .insert(key.clone(), GpuEnvironment { levels, sh, upper });
        }
        Ok(self.envs.get(key))
    }

    /// The environment for `key`, if made (no work started).
    pub(crate) fn get(&self, key: &EnvKey) -> Option<&GpuEnvironment> {
        self.envs.get(key)
    }

    /// Whether an environment is still being prefiltered.
    pub(crate) fn pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Whether the environment for `map` is already prefiltered and on the GPU.
    pub(crate) fn holds(&self, map: &AssetRef) -> bool {
        self.envs.contains_key(&EnvKey::Map(map.clone()))
    }

    /// Drops the environment for `map` (and any prefiltering of it); returns its textures, which
    /// the caller destroys once no frame in flight uses them.
    pub(crate) fn forget(&mut self, map: &AssetRef) -> Vec<Texture> {
        self.forget_key(&EnvKey::Map(map.clone()))
    }

    /// [`Self::forget`] for any source.
    pub(crate) fn forget_key(&mut self, key: &EnvKey) -> Vec<Texture> {
        self.pending.remove(key);
        self.envs
            .remove(key)
            .map(|e| e.levels.into_iter().map(|(t, _)| t).collect())
            .unwrap_or_default()
    }

    pub(crate) fn destroy(&mut self, device: &dyn Device) {
        if let Some((lut, _)) = self.lut.take() {
            device.destroy_texture(lut);
        }
        self.envs
            .values()
            .flat_map(|e| &e.levels)
            .for_each(|(t, _)| device.destroy_texture(*t));
        self.envs.clear();
    }
}
