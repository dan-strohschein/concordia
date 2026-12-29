//! Interests (M23a 23a.1, ADR-0303): what an actor tracks and why, each under a name the game
//! chooses. An interest fills the blackboard keys `<name>` and `<name>_position`.

use std::collections::BTreeMap;

use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::{BbType, BbValue, Blackboard, Remembered};

/// Which sides an interest notices.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Notice")]
pub enum Notice {
    /// Every side but the actor's own.
    #[default]
    OtherSides,
    /// These sides (its own may be one).
    Sides(Vec<String>),
}

impl Notice {
    /// Whether an actor of side `own` notices one of side `other`.
    pub(crate) fn takes(&self, own: Option<&String>, other: &String) -> bool {
        match self {
            Self::OtherSides => own != Some(other),
            Self::Sides(sides) => sides.contains(other),
        }
    }
}

/// How an interest chooses among everything it remembers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Pick")]
pub enum Pick {
    /// The strongest memory.
    #[default]
    Strongest,
    /// The one last sensed nearest.
    Nearest,
}

/// One thing an actor tracks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
#[reflect(name = "ai.Interest")]
pub struct Interest {
    /// Whom it notices.
    pub notices: Notice,
    /// Whom it chooses.
    pub pick: Pick,
    /// Off: it notices nobody and its keys are cleared.
    pub enabled: bool,
}

impl Default for Interest {
    fn default() -> Self {
        Self {
            notices: Notice::default(),
            pick: Pick::default(),
            enabled: true,
        }
    }
}

/// What an actor with an `ai.Perceiver` tracks, by name.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Interests", category = "AI", default)]
#[serde(default, deny_unknown_fields)]
pub struct Interests {
    /// Interests by name: `threat`, `ward`, `food`…
    pub by_name: BTreeMap<String, Interest>,
}

impl Interests {
    /// Whether any interest of an actor of side `own` notices one of side `other`.
    pub(crate) fn notice(&self, own: Option<&String>, other: &String) -> bool {
        self.by_name
            .values()
            .any(|i| i.enabled && i.notices.takes(own, other))
    }
}

/// The memory `pick` chooses (ties: the lower entity id).
pub(crate) fn choose<'a>(
    entries: impl Iterator<Item = &'a Remembered>,
    pick: Pick,
    from: Vec3,
) -> Option<&'a Remembered> {
    let worth = |e: &Remembered| match pick {
        Pick::Strongest => e.strength,
        Pick::Nearest => -(Vec3::from_array(e.position) - from).length_squared(),
    };
    entries.fold(None, |best, e| match best {
        Some(b) if worth(b) >= worth(e) => Some(b),
        _ => Some(e),
    })
}

/// Writes `found` to `name` and `name_position`, where the tree declares them.
pub(crate) fn write_keys(bb: &mut Blackboard, name: &str, found: Option<&Remembered>) {
    if bb.keys.get(name) == Some(&BbType::Entity) {
        let _ = bb.set(
            name,
            found.map_or(BbValue::None, |e| BbValue::Entity(e.entity)),
        );
    }
    let position = format!("{name}_position");
    if bb.keys.get(&position) == Some(&BbType::Vec3) {
        let _ = bb.set(
            &position,
            found.map_or(BbValue::None, |e| BbValue::Vec3(e.position)),
        );
    }
}
