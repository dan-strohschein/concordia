//! Crowds that think in groups (M7 7.7, P2): agents near each other share one mind, a group entity
//! whose brain sends all of them (`concordia-terra-crowd` forms and leads the groups).

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// This crowd agent goes where its group's mind sends it. The crowd groups agents with equal
/// `CrowdMind`s by place. Remove it and the agent leaves its group (and may get a brain of its own).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Navigation", default)]
#[serde(default, deny_unknown_fields)]
pub struct CrowdMind {
    /// The template each group's entity is spawned from (its brain); empty: a bare group, whose
    /// `NavAgent.target` the game sets.
    pub template: String,
    /// Most members of a group (at least 1).
    #[reflect(range(min = 1.0, max = 100000.0))]
    pub group_size: u32,
}

impl Default for CrowdMind {
    fn default() -> Self {
        Self {
            template: String::new(),
            group_size: 100,
        }
    }
}

/// A group of crowd agents, on the entity that thinks for them. Its `NavAgent.target` is where the
/// group goes, and its `Transform` follows the middle of its members. Written by the crowd.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Navigation", default)]
#[serde(default, deny_unknown_fields)]
pub struct CrowdGroup {
    /// The mind its members asked for.
    pub mind: CrowdMind,
    /// How many members it has.
    pub members: u32,
}

/// A crowd agent's place in its group. Written by the crowd.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Navigation")]
#[serde(deny_unknown_fields)]
pub struct CrowdMember {
    /// The entity with the `CrowdGroup`.
    pub group: EntityId,
    /// Its place, sideways from the group's middle: it walks to the group's target plus this.
    pub place: Vec3,
    /// It couldn't join the group's path, so it plans its own to this target.
    pub alone: bool,
}
