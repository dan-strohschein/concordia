//! The test room's rules, module `room` (M23a 23a.7): the player walks, keys bring actors in, and
//! an action only shows: the actor flashes, swells, and nudges the player. Nobody is ever hurt.
//! Everything an actor decides is in its profile and brain, under `ai/`.

mod actors;
mod engine;
mod player;

use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_script_guest::math::{cosf, sinf};
use concordia_script_guest::scene::Transform;
use concordia_script_guest::ui::UiText;
use concordia_script_guest::{
    EntityId, InputActions, Module, ModuleDesc, Phase, RunCtx, describe_type, export_module,
    processor,
};
use engine::{ActAborted, ActStarted, CharacterMotion};
use serde::{Deserialize, Serialize};

/// The player, and what they have switched on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "room.Walker", default)]
pub struct Walker {
    /// Where they face, in radians from +Z toward +X.
    pub yaw: f32,
    /// The camera is behind them, not above.
    pub behind: bool,
    /// How fast a nudge still pushes them (m/s).
    pub push: Vec3,
    /// Actors' minds are off.
    pub mindless: bool,
    /// Everyone is frightened.
    pub frightened: bool,
}

impl Default for Walker {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            behind: false,
            push: Vec3::ZERO,
            mindless: false,
            frightened: false,
        }
    }
}

/// A body made of plain shapes, and the action it shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "room.Look", default)]
pub struct Look {
    /// The shape (an asset reference).
    pub mesh: String,
    /// Its colour (an asset reference).
    pub material: String,
    /// Its width, height and depth in metres.
    pub size: Vec3,
    /// The entity that shows it (none: not made yet).
    pub body: Option<EntityId>,
    /// The number of the action it shows (none: no action).
    pub act: Option<u64>,
    /// Ticks until that ends.
    pub ticks_left: u32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            mesh: "builtin:mesh/cube".into(),
            material: "builtin:material/default".into(),
            size: Vec3::ONE,
            body: None,
            act: None,
            ticks_left: 0,
        }
    }
}

/// Goes away after some ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "room.Fades", default)]
pub struct Fades {
    /// Ticks left.
    pub ticks: u32,
}

/// The camera on the player.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "room.Follow", default)]
pub struct Follow;

/// The line that says how many actors there are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "room.Status", default)]
pub struct Status;

/// Signal on the player, every tick: where they are and what is switched on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "room.Where", default)]
pub struct Where {
    /// Their feet.
    pub at: Vec3,
    /// Where they face.
    pub yaw: f32,
    /// The camera is behind them.
    pub behind: bool,
    /// Actors' minds are off.
    pub mindless: bool,
    /// Everyone is frightened.
    pub frightened: bool,
}

/// Signal on the player: everyone's mind or fear was switched, or everyone goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "room.Everyone", default)]
pub struct Everyone {
    /// Minds off.
    pub mindless: bool,
    /// Frightened.
    pub frightened: bool,
    /// Leave the room.
    pub leave: bool,
}

/// Signal on the player: someone nudged them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "room.Nudge", default)]
pub struct Nudge {
    /// Which way, and how fast (m/s).
    pub push: Vec3,
}

/// Signal, every tick there are actors: how many.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "room.Count", default)]
pub struct Count {
    /// Actors, without the player.
    pub actors: u32,
}

/// A turn of `angle` radians about the vertical.
fn yaw(angle: f32) -> Quat {
    Quat::from_xyzw(0.0, sinf(angle / 2.0), 0.0, cosf(angle / 2.0))
}

/// The level direction at `angle`.
fn toward(angle: f32) -> Vec3 {
    Vec3::new(sinf(angle), 0.0, cosf(angle))
}

/// The module.
pub struct Room;

impl Module for Room {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "room".into(),
            version: 1,
            types: Vec::new(),
            components: vec![
                describe_type::<Walker>(),
                describe_type::<Look>(),
                describe_type::<Fades>(),
                describe_type::<Follow>(),
                describe_type::<Status>(),
            ],
            signals: vec![
                describe_type::<Where>(),
                describe_type::<Everyone>(),
                describe_type::<Nudge>(),
                describe_type::<Count>(),
            ],
            traits: Vec::new(),
            processors: vec![
                processor("room.walk", Phase::PrePhysics)
                    .writes::<Walker>()
                    .reads::<InputActions>()
                    .writes::<Transform>()
                    .writes::<CharacterMotion>()
                    .receives::<Nudge>()
                    .after("input.actions")
                    .build(),
                processor("room.keys", Phase::PrePhysics)
                    .writes::<Walker>()
                    .reads::<InputActions>()
                    .reads::<Transform>()
                    .after("room.walk")
                    .build(),
                processor("room.actors", Phase::PostPhysics)
                    .writes::<Look>()
                    .reads::<Transform>()
                    .receives::<ActStarted>()
                    .receives::<ActAborted>()
                    .receives::<Where>()
                    .receives::<Everyone>()
                    .build(),
                processor("room.fades", Phase::PostPhysics)
                    .writes::<Fades>()
                    .build(),
                processor("room.follow", Phase::PostPhysics)
                    .with::<Follow>()
                    .writes::<Transform>()
                    .receives::<Where>()
                    .build(),
                processor("room.status", Phase::FrameEnd)
                    .with::<Status>()
                    .writes::<UiText>()
                    .receives::<Where>()
                    .receives::<Count>()
                    .build(),
            ],
            ..Default::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "room.walk" => player::walk(ctx),
            "room.keys" => player::keys(ctx),
            "room.actors" => actors::show(ctx),
            "room.fades" => actors::fade(ctx),
            "room.follow" => player::follow(ctx),
            "room.status" => player::status(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

export_module!(Room);
