//! `res://scripts/mover.gd`: moves the player from its held actions. The scripted input file
//! becomes the run's replay (`translate.oracle`), so `_physics_process`'s press/release replay
//! is the engine's input; `Input.get_vector` reads `InputActions`; `move_and_slide` is the
//! controller's `CharacterMotion` (horizontal: the controller owns gravity and the floor).

use std::collections::BTreeMap;

use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_script_guest::math::sqrt;
use concordia_script_guest::{EntityId, RunCtx};
use serde::{Deserialize, Serialize};

use crate::engine::{CharacterMotion, InputActions};

/// GDScript class `Mover` (res://scripts/mover.gd:1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "grove.Mover", default)]
pub struct Mover {
    /// `@export_file var input_path: String` (res://scripts/mover.gd:5): kept for the record;
    /// the replay carries its presses.
    pub input_path: String,
    /// `@export var speed: float = 4.0` (res://scripts/mover.gd:6).
    pub speed: f64,
    /// `@export var animation_tree: AnimationTree` (res://scripts/mover.gd:7).
    pub animation_tree: Option<EntityId>,
    /// Whether it moved this tick (`_animate`'s argument).
    pub moving: bool,
}

impl Default for Mover {
    fn default() -> Self {
        Self {
            input_path: String::new(),
            speed: 4.0,
            animation_tree: None,
            moving: false,
        }
    }
}

/// One scripted input: the action and whether it is pressed.
pub type InputEvent = (String, bool);

/// `Input.get_vector("move_left", "move_right", "move_forward", "move_back")` for held
/// buttons: x right, y back, its length limited to 1.
pub fn get_vector(pressed: impl Fn(&str) -> bool) -> [f64; 2] {
    let axis = |neg: &str, pos: &str| {
        f64::from(u8::from(pressed(pos))) - f64::from(u8::from(pressed(neg)))
    };
    let (x, y) = (
        axis("move_left", "move_right"),
        axis("move_forward", "move_back"),
    );
    let length = sqrt(x * x + y * y);
    if length > 1.0 {
        [x / length, y / length]
    } else {
        [x, y]
    }
}

impl Mover {
    /// GDScript `func _physics_process` (res://scripts/mover.gd:20): the horizontal velocity
    /// for `input` (from [`get_vector`]).
    pub fn physics_process(&mut self, input: [f64; 2]) -> [f64; 2] {
        self.moving = input != [0.0, 0.0];
        [input[0] * self.speed, input[1] * self.speed]
    }

    /// GDScript `func _read_events` (res://scripts/mover.gd:42): `<tick> <action>
    /// press|release` lines by tick; `#` starts a comment and other lines are skipped.
    pub fn read_events(text: &str) -> BTreeMap<i64, Vec<InputEvent>> {
        let mut events: BTreeMap<i64, Vec<InputEvent>> = BTreeMap::new();
        for line in text.split('\n') {
            let words: Vec<&str> = line
                .split('#')
                .next()
                .unwrap_or("")
                .split(' ')
                .filter(|w| !w.is_empty())
                .collect();
            let [tick, action, verb] = words.as_slice() else {
                continue;
            };
            let tick = tick.parse::<i64>().unwrap_or(0);
            events
                .entry(tick)
                .or_default()
                .push(((*action).to_owned(), *verb == "press"));
        }
        events
    }
}

/// `grove.mover`: sets each mover's `CharacterMotion` from its held move actions.
pub(crate) fn run(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let actions: Vec<InputActions> = ctx.read()?;
    let mut movers: Vec<Mover> = ctx.read()?;
    let motions: Vec<CharacterMotion> = movers
        .iter_mut()
        .zip(&actions)
        .map(|(mover, actions)| {
            let [x, z] = mover.physics_process(get_vector(|a| actions.pressed(a)));
            CharacterMotion {
                velocity: Vec3::new(x as f32, 0.0, z as f32),
            }
        })
        .collect();
    ctx.write(&movers)?;
    ctx.write(&motions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diagonal_is_limited_to_length_one() {
        let held = |a: &str| a == "move_forward" || a == "move_right";
        let [x, y] = get_vector(held);
        let half = core::f64::consts::FRAC_1_SQRT_2;
        assert!(
            (x - half).abs() < 1e-12 && (y + half).abs() < 1e-12,
            "{x}, {y}"
        );
    }

    #[test]
    fn moving_follows_the_input() {
        let mut mover = Mover::default();
        mover.physics_process([1.0, 0.0]);
        assert!(mover.moving);
        mover.physics_process([0.0, 0.0]);
        assert!(!mover.moving);
    }
}
