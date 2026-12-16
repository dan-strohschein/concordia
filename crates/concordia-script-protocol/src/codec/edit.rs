//! M21 21.37's commands in the native run envelope: body changes (tag 13, then the op's tag),
//! parenting (14: the child, a flag, the parent), subtree despawns (15) and patches (16: target,
//! component name, JSON text).

use concordia_core::math::Vec3;

use super::{Reader, Writer, invalid};
use crate::ProtocolError;
use crate::body::BodyOp;

impl Writer {
    pub(super) fn body(&mut self, op: &BodyOp) {
        match *op {
            BodyOp::Impulse {
                entity,
                linear,
                angular,
            } => {
                self.u8(0);
                self.ids(&[entity]);
                self.vec3(linear);
                self.vec3(angular);
            }
            BodyOp::Force {
                entity,
                force,
                torque,
            } => {
                self.u8(1);
                self.ids(&[entity]);
                self.vec3(force);
                self.vec3(torque);
            }
            BodyOp::Ignore {
                entity,
                other,
                ignore,
            } => {
                self.u8(2);
                self.ids(&[entity]);
                self.ids(&[other]);
                self.u8(u8::from(ignore));
            }
        }
    }

    pub(super) fn vec3(&mut self, v: Vec3) {
        for c in v.to_array() {
            self.u32(c.to_bits());
        }
    }
}

impl Reader<'_> {
    pub(super) fn body(&mut self) -> Result<BodyOp, ProtocolError> {
        Ok(match self.u8()? {
            0 => BodyOp::Impulse {
                entity: self.entity()?,
                linear: self.vec3()?,
                angular: self.vec3()?,
            },
            1 => BodyOp::Force {
                entity: self.entity()?,
                force: self.vec3()?,
                torque: self.vec3()?,
            },
            2 => BodyOp::Ignore {
                entity: self.entity()?,
                other: self.entity()?,
                ignore: self.flag("ignore")?,
            },
            tag => return Err(invalid(format!("unknown body op tag {tag}"))),
        })
    }

    pub(super) fn vec3(&mut self) -> Result<Vec3, ProtocolError> {
        Ok(Vec3::new(
            f32::from_bits(self.u32()?),
            f32::from_bits(self.u32()?),
            f32::from_bits(self.u32()?),
        ))
    }
}
