//! Data interface bindings on the GPU (M11 11.10b, ADR-0243): one interface buffer per kernel
//! dispatch, packed by `concordia_sparx::interface::pack_table` from every instance's records,
//! with each record's resources resolved to bindless indices. Interfaces stay GPU-free; this is
//! the one place their resources meet the device.

use std::collections::BTreeMap;

use concordia_rhi::{Buffer, Device, Texture};
use concordia_sparx::interface::{
    FrameData, FrameInputs, InterfaceBinding, InterfaceRegistry, ResourceRef, pack_table,
    resolve_table,
};

use crate::RenderError;
use crate::gpu::Uploads;

/// The frame's data interface inputs: what interfaces bind from (GPU-free) and the GPU resources
/// their records name.
#[derive(Debug, Clone, Copy)]
pub struct InterfaceResources<'a> {
    /// Last frame's depth view, the clipmap's levels, CPU texture copies, curve assets.
    pub data: &'a FrameData,
    /// Last frame's depth (`scene_depth`; a sampled bindless texture, depth in `r`).
    pub scene_depth: Option<Texture>,
    /// The SDF clipmap's level rows (`clipmap.slang`'s `clip_level`; `scene_sdf`).
    pub sdf_levels: Option<Buffer>,
    /// Texture assets by reference (`texture`).
    pub textures: &'a BTreeMap<String, Texture>,
}

/// Builds interface buffers; keeps the data buffers it uploads (curve LUTs) by content key, so
/// each is uploaded once.
#[derive(Debug)]
pub struct InterfaceBinder {
    registry: InterfaceRegistry,
    data: BTreeMap<String, Buffer>,
}

impl Default for InterfaceBinder {
    fn default() -> Self {
        Self::new(InterfaceRegistry::builtins())
    }
}

impl InterfaceBinder {
    /// A binder over `registry`'s interfaces.
    pub fn new(registry: InterfaceRegistry) -> Self {
        Self {
            registry,
            data: BTreeMap::new(),
        }
    }

    /// The interfaces it binds.
    pub fn registry(&self) -> &InterfaceRegistry {
        &self.registry
    }

    /// The records of `interfaces` (a kernel's, in slot order) for one instance.
    pub fn records(
        &self,
        interfaces: &[String],
        inputs: &FrameInputs,
    ) -> Result<Vec<InterfaceBinding>, RenderError> {
        interfaces
            .iter()
            .map(|name| {
                let interface = self.registry.get(name).ok_or_else(|| {
                    RenderError::Sparx(format!("no `{name}` data interface is registered"))
                })?;
                interface
                    .bind(inputs)
                    .map_err(|e| RenderError::Sparx(e.to_string()))
            })
            .collect()
    }

    /// The interface buffer's words for `records` (per slice, one record per slot), with every
    /// resource resolved; new data buffers are uploaded through `up`.
    pub(crate) fn table(
        &mut self,
        device: &dyn Device,
        up: &mut Uploads,
        slots: usize,
        records: &[Vec<InterfaceBinding>],
        resources: Option<&InterfaceResources>,
    ) -> Result<Vec<u32>, RenderError> {
        let table = pack_table(slots, records).map_err(RenderError::Sparx)?;
        let mut failure = None;
        let words = resolve_table(&table, |r| {
            self.index(device, up, r, resources).map_err(|e| {
                let text = e.to_string();
                failure = Some(e);
                text
            })
        });
        match (words, failure) {
            (Ok(words), _) => Ok(words),
            (Err(_), Some(e)) => Err(e),
            (Err(text), None) => Err(RenderError::Sparx(text)),
        }
    }

    /// The bindless index of `r`.
    fn index(
        &mut self,
        device: &dyn Device,
        up: &mut Uploads,
        r: &ResourceRef,
        resources: Option<&InterfaceResources>,
    ) -> Result<u32, RenderError> {
        let missing = |what: &str| {
            RenderError::Sparx(format!(
                "a data interface binds {what}, which this frame doesn't provide"
            ))
        };
        let texture = |t: Option<Texture>, what: &str| -> Result<u32, RenderError> {
            let t = t.ok_or_else(|| missing(what))?;
            Ok(device.texture_index(t)?.0)
        };
        match r {
            ResourceRef::SceneDepth => {
                texture(resources.and_then(|r| r.scene_depth), "last frame's depth")
            }
            ResourceRef::SdfClipmap => {
                let b = resources
                    .and_then(|r| r.sdf_levels)
                    .ok_or_else(|| missing("the SDF clipmap"))?;
                Ok(device.buffer_index(b)?.0)
            }
            ResourceRef::Texture(name) => texture(
                resources.and_then(|r| r.textures.get(name).copied()),
                &format!("the texture `{name}`"),
            ),
            ResourceRef::Data { key, bytes } => {
                let buffer = match self.data.get(key) {
                    Some(b) => *b,
                    None => {
                        let b = up.buffer(device, bytes, "sparx interface data")?;
                        self.data.insert(key.clone(), b);
                        b
                    }
                };
                Ok(device.buffer_index(buffer)?.0)
            }
        }
    }

    /// Destroys the data buffers (after the GPU has finished with them).
    pub fn destroy(&mut self, device: &dyn Device) {
        for (_, b) in std::mem::take(&mut self.data) {
            device.destroy_buffer(b);
        }
    }
}
