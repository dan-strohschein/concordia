//! A missing field the whole default skips when serialising (`skip_serializing_if`) takes its
//! own type's default, not zeros (M21 21.109: a JSON-spawned camera refused every script patch
//! over its skipped SSAO block's zero radius).

use concordia_reflect::{DynamicValue, Reflect};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// A nested block with a bounded field whose default is inside its range.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default)]
struct Block {
    /// A reach.
    #[reflect(range(min = 0.01, max = 100.0))]
    radius: f32,
    /// How strong (0: off).
    strength: f32,
}

impl Default for Block {
    fn default() -> Self {
        Self {
            radius: 1.0,
            strength: 0.0,
        }
    }
}

impl Block {
    fn is_off(&self) -> bool {
        self.strength == 0.0
    }
}

/// An owner whose default omits the block while it is off.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default)]
struct Owner {
    /// A plain field.
    level: f32,
    /// Skipped while off.
    #[serde(skip_serializing_if = "Block::is_off")]
    block: Block,
}

#[test]
fn a_field_the_whole_default_skips_takes_its_own_types_default() {
    let value = DynamicValue::from_json(Owner::type_info(), json!({"level": 2.0}))
        .expect("the skipped block fills from Block's default");
    let back = serde_json::to_value(&value).unwrap();
    let owner: Owner = serde_json::from_value(back).unwrap();
    assert_eq!(
        owner,
        Owner {
            level: 2.0,
            block: Block::default()
        }
    );
}
