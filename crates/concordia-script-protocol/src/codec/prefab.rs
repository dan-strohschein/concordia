//! M21 21.41's prefab spawns in the native run envelope (tag 18): the root target, the reference,
//! a flagged transform (translation, rotation, scale), a flagged parent target, then the
//! overrides (node path and value each).

use concordia_core::math::Quat;

use super::{Reader, Writer};
use crate::ProtocolError;
use crate::prefab::{PrefabOverride, PrefabSpawn, SpawnTransform};

impl Writer {
    pub(super) fn prefab(&mut self, spawn: &PrefabSpawn) {
        self.target(&spawn.root);
        self.str(&spawn.prefab);
        self.u8(u8::from(spawn.transform.is_some()));
        if let Some(t) = &spawn.transform {
            self.vec3(t.translation);
            for c in t.rotation.to_array() {
                self.u32(c.to_bits());
            }
            self.vec3(t.scale);
        }
        self.u8(u8::from(spawn.parent.is_some()));
        if let Some(parent) = &spawn.parent {
            self.target(parent);
        }
        self.len(spawn.overrides.len());
        for o in &spawn.overrides {
            self.str(&o.node);
            self.value(&o.value);
        }
    }
}

impl Reader<'_> {
    pub(super) fn prefab(&mut self) -> Result<PrefabSpawn, ProtocolError> {
        let root = self.target()?;
        let prefab = self.string()?;
        let transform = match self.flag("transform")? {
            true => Some(SpawnTransform {
                translation: self.vec3()?,
                rotation: Quat::from_xyzw(self.f32()?, self.f32()?, self.f32()?, self.f32()?),
                scale: self.vec3()?,
            }),
            false => None,
        };
        let parent = match self.flag("parent")? {
            true => Some(self.target()?),
            false => None,
        };
        let overrides = self.list(|r| {
            Ok(PrefabOverride {
                node: r.string()?,
                value: r.value()?,
            })
        })?;
        Ok(PrefabSpawn {
            root,
            prefab,
            transform,
            parent,
            overrides,
        })
    }

    fn f32(&mut self) -> Result<f32, ProtocolError> {
        Ok(f32::from_bits(self.u32()?))
    }
}
