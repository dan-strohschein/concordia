//! The `concordia:game/edits` imports (M21 21.37): parenting, subtree despawns, component patches
//! and body changes, checked here and kept with the run's output like asset commands.

use concordia_core::math::Vec3;
use concordia_script::protocol::Command;
use concordia_script::protocol::body::BodyOp;
use concordia_script::protocol::edit::check_patch;

use crate::assets::entity_id;
use crate::bindings::concordia::game::edits as w;
use crate::bindings::concordia::game::queries::Vec3 as WitVec3;
use crate::bindings::concordia::game::types::{EntityId as WitId, Target as WitTarget};
use crate::convert::target;

impl w::Host for crate::backend::RunState {
    fn set_parent(&mut self, child: WitTarget, parent: Option<WitTarget>) -> Result<(), String> {
        self.count_out();
        let command = Command::SetParent {
            child: target(child)?,
            parent: parent.map(target).transpose()?,
        };
        self.assets.commands.push(command);
        Ok(())
    }

    fn despawn_tree(&mut self, entity: WitTarget) -> Result<(), String> {
        self.count_out();
        self.assets
            .commands
            .push(Command::DespawnTree(target(entity)?));
        Ok(())
    }

    fn patch(&mut self, entity: WitTarget, component: String, patch: String) -> Result<(), String> {
        self.count_out();
        check_patch(&component, &patch)?;
        self.assets.commands.push(Command::Patch {
            target: target(entity)?,
            component,
            patch,
        });
        Ok(())
    }

    fn add_impulse(
        &mut self,
        entity: WitId,
        linear: WitVec3,
        angular: WitVec3,
    ) -> Result<(), String> {
        self.count_out();
        self.body(BodyOp::Impulse {
            entity: entity_id(entity)?,
            linear: vec3(linear),
            angular: vec3(angular),
        })
    }

    fn add_force(&mut self, entity: WitId, force: WitVec3, torque: WitVec3) -> Result<(), String> {
        self.count_out();
        self.body(BodyOp::Force {
            entity: entity_id(entity)?,
            force: vec3(force),
            torque: vec3(torque),
        })
    }

    fn reserve_id(&mut self, spawn: u32, id: WitId) -> Result<(), String> {
        self.count_out();
        let id = entity_id(id)?;
        let expected = concordia_script::protocol::spawn_id(self.assets.seed, spawn);
        if id != expected {
            return Err(format!(
                "reserve-id: {id} is not spawn {spawn}'s id for this run (spawn_id(seed, n))"
            ));
        }
        self.assets.commands.push(Command::ReserveId { spawn, id });
        Ok(())
    }

    fn ignore_when_moving(
        &mut self,
        entity: WitId,
        other: WitId,
        ignore: bool,
    ) -> Result<(), String> {
        self.count_out();
        self.body(BodyOp::Ignore {
            entity: entity_id(entity)?,
            other: entity_id(other)?,
            ignore,
        })
    }
}

impl crate::backend::RunState {
    fn body(&mut self, op: BodyOp) -> Result<(), String> {
        op.check()?;
        self.assets.commands.push(Command::Body(op));
        Ok(())
    }
}

fn vec3(v: WitVec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}
