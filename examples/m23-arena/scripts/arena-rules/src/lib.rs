//! The M23 arena's rules, module `arena` (M23c): health, blows, warnings, interrupts, the player
//! and the scenarios. The engine knows none of this: it asks for an action by name and hears how
//! it went. Everything an actor decides is in its profile and brain, under `ai/`.

pub mod blows;
mod bodies;
mod engine;
mod fight;
mod player;
mod scenarios;

use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_script_guest::math::{cosf, sinf};
use concordia_script_guest::scene::Transform;
use concordia_script_guest::ui::UiText;
use concordia_script_guest::{
    EntityId, InputActions, Module, ModuleDesc, Phase, RunCtx, describe_type, export_module,
    processor,
};
use engine::{ActAborted, ActStarted, AnimGraphPlayer, CharacterMotion};
use serde::{Deserialize, Serialize};

/// The player.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Walker", default)]
pub struct Walker {
    /// Where they face, in radians from +Z toward +X.
    pub yaw: f32,
    /// Ticks left of a dodge, which nothing hits.
    pub dodging: u32,
    /// Which way the dodge goes.
    pub dodge_way: Vec3,
    /// Ticks until they can dodge again.
    pub tired: u32,
    /// The hard setting.
    pub hard: bool,
    /// The scenario being played (empty: none yet).
    pub scenario: String,
    /// How many were started: fighters of an earlier one leave.
    pub round: u32,
}

/// Where a blow stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Stage")]
pub enum Stage {
    /// Not landed yet.
    #[default]
    WindUp,
    /// Landed; not free yet.
    Recover,
    /// Interrupted; not free yet.
    Reel,
}

/// A blow in progress.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Blow", default)]
pub struct Blow {
    /// The action's name.
    pub action: String,
    /// The engine's number for it (none: the player's own).
    pub act: Option<u64>,
    /// Where it stands.
    pub stage: Stage,
    /// Ticks left of that.
    pub left: u32,
    /// Which way it goes, settled when it starts.
    pub aim: Vec3,
    /// The warning on the ground.
    pub warning: Option<EntityId>,
}

/// An arrow in the air.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Arrow")]
pub struct Arrow {
    /// What shows it.
    pub body: EntityId,
    /// Where it is.
    pub at: Vec3,
    /// Metres a second.
    pub velocity: Vec3,
    /// Ticks until it drops.
    pub left: u32,
    /// Health it takes.
    pub damage: f32,
}

/// Someone who fights.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Fighter", default)]
pub struct Fighter {
    /// Health left.
    pub health: f32,
    /// Health at the start.
    pub most: f32,
    /// On the player's side. Friends can't hurt each other.
    pub friend: bool,
    /// Its health marks change how it fights.
    pub boss: bool,
    /// How many health marks it has passed.
    pub phase: u32,
    /// The scenario it belongs to.
    pub round: u32,
    /// What it is doing.
    pub blow: Option<Blow>,
    /// Its arrows in the air.
    pub arrows: Vec<Arrow>,
    /// Ticks since it fell (none: it stands).
    pub fallen: Option<u32>,
}

impl Default for Fighter {
    fn default() -> Self {
        Self {
            health: 100.0,
            most: 100.0,
            friend: false,
            boss: false,
            phase: 0,
            round: 0,
            blow: None,
            arrows: Vec::new(),
            fallen: None,
        }
    }
}

/// How a fighter looks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Look", default)]
pub struct Look {
    /// The colour of its clothes (an asset reference).
    pub material: String,
    /// Its size, against a person.
    pub size: f32,
    /// The model (none: not made yet).
    pub body: Option<EntityId>,
    /// The post over its head that shows its health.
    pub bar: Option<EntityId>,
    /// Where it was last tick.
    pub last: Vec3,
    /// The walk it was last given.
    pub walk: f32,
    /// How far it leans, in radians.
    pub lean: f32,
    /// The health its bar shows.
    pub shown: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            material: "builtin:material/default".into(),
            size: 1.0,
            body: None,
            bar: None,
            last: Vec3::ZERO,
            walk: 0.0,
            lean: 0.0,
            shown: 0.0,
        }
    }
}

/// On a model's animated part: whose it is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Puppet")]
pub struct Puppet {
    /// The fighter.
    pub of: EntityId,
}

/// The camera on the player.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Follow", default)]
pub struct Follow;

/// The line that says how the fight goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Status", default)]
pub struct Status;

/// Signal on the player, every tick.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Where", default)]
pub struct Where {
    /// Their feet.
    pub at: Vec3,
    /// Nothing hits them now.
    pub dodging: bool,
    /// The hard setting.
    pub hard: bool,
    /// The scenario.
    pub scenario: String,
}

/// Signal on the player: they start a blow.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Swing", default)]
pub struct Swing {
    /// Which.
    pub action: String,
    /// Where they face.
    pub yaw: f32,
}

/// Signal on the player: a scenario starts, and fighters of earlier ones leave.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Begin", default)]
pub struct Begin {
    /// Its number.
    pub round: u32,
    /// The player's health in it.
    pub health: f32,
}

/// Signal: this fighter's blow landed (whether or not it hit anyone).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Landed", default)]
pub struct Landed {
    /// Which.
    pub action: String,
}

/// Signal: this fighter's wind-up was interrupted.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Interrupted", default)]
pub struct Interrupted {
    /// Which blow.
    pub action: String,
}

/// Signal: this fighter was hurt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Hurt")]
pub struct Hurt {
    /// By whom.
    pub by: EntityId,
    /// Health it lost.
    pub damage: f32,
}

/// Signal: this fighter fell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Fell", default)]
pub struct Fell;

/// Signal on the boss: it passed a health mark.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.PhaseBegan", default)]
pub struct PhaseBegan {
    /// 1 or 2.
    pub phase: u32,
}

/// Signal on the player, every tick: how the fight goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Tally", default)]
pub struct Tally {
    /// The player's health.
    pub health: f32,
    /// Foes standing.
    pub foes: u32,
    /// The boss's health, as a share (0: no boss).
    pub boss: f32,
}

/// Signal on a puppet: how its fighter moves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "arena.Pace", default)]
pub struct Pace {
    /// The graph's `walk_amount`.
    pub walk: f32,
    /// Flinch.
    pub flinch: bool,
}

/// A turn of `angle` radians about the vertical.
fn yaw(angle: f32) -> Quat {
    Quat::from_xyzw(0.0, sinf(angle / 2.0), 0.0, cosf(angle / 2.0))
}

/// A turn of `down` radians forward, about X.
fn pitch(down: f32) -> Quat {
    Quat::from_xyzw(sinf(down / 2.0), 0.0, 0.0, cosf(down / 2.0))
}

/// The level direction at `angle`.
fn toward(angle: f32) -> Vec3 {
    Vec3::new(sinf(angle), 0.0, cosf(angle))
}

/// The module.
pub struct Arena;

impl Module for Arena {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "arena".into(),
            version: 1,
            types: vec![
                describe_type::<Stage>(),
                describe_type::<Blow>(),
                describe_type::<Arrow>(),
            ],
            components: vec![
                describe_type::<Walker>(),
                describe_type::<Fighter>(),
                describe_type::<Look>(),
                describe_type::<Puppet>(),
                describe_type::<Follow>(),
                describe_type::<Status>(),
            ],
            signals: vec![
                describe_type::<Where>(),
                describe_type::<Swing>(),
                describe_type::<Begin>(),
                describe_type::<Landed>(),
                describe_type::<Interrupted>(),
                describe_type::<Hurt>(),
                describe_type::<Fell>(),
                describe_type::<PhaseBegan>(),
                describe_type::<Tally>(),
                describe_type::<Pace>(),
            ],
            processors: vec![
                processor("arena.walk", Phase::PrePhysics)
                    .writes::<Walker>()
                    .reads::<InputActions>()
                    .reads::<Fighter>()
                    .writes::<Transform>()
                    .writes::<CharacterMotion>()
                    .after("input.actions")
                    .build(),
                processor("arena.fight", Phase::PostPhysics)
                    .writes::<Fighter>()
                    .reads::<Transform>()
                    .receives::<ActStarted>()
                    .receives::<ActAborted>()
                    .receives::<Swing>()
                    .receives::<Where>()
                    .receives::<Begin>()
                    .build(),
                processor("arena.bodies", Phase::PostPhysics)
                    .writes::<Look>()
                    .reads::<Fighter>()
                    .reads::<Transform>()
                    .receives::<Hurt>()
                    .after("arena.fight")
                    .build(),
                processor("arena.puppets", Phase::PrePhysics)
                    .reads::<Puppet>()
                    .writes::<AnimGraphPlayer>()
                    .receives::<Pace>()
                    .build(),
                processor("arena.follow", Phase::PostPhysics)
                    .with::<Follow>()
                    .writes::<Transform>()
                    .receives::<Where>()
                    .build(),
                processor("arena.status", Phase::FrameEnd)
                    .with::<Status>()
                    .writes::<UiText>()
                    .receives::<Where>()
                    .receives::<Tally>()
                    .build(),
            ],
            ..Default::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "arena.walk" => player::walk(ctx),
            "arena.fight" => fight::fight(ctx),
            "arena.bodies" => bodies::show(ctx),
            "arena.puppets" => bodies::animate(ctx),
            "arena.follow" => player::follow(ctx),
            "arena.status" => player::status(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

export_module!(Arena);
