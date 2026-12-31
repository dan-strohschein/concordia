//! The co-op sample's rules, module `coop` (M22 22.3e): up to four players shoot husks and pick up
//! the embers they leave.
//!
//! Each file is one side of the game:
//! - `server`: everything that decides (husks, hits, damage, embers, who is in). Clients never run it.
//! - `predicted`: firing, which the player's own client runs at once and the server decides.
//! - `client`: keys, camera, shapes and text. The server never runs it.

mod client;
mod engine;
mod predicted;
mod server;

use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_script_guest::scene::Transform;
use concordia_script_guest::ui::UiText;
use concordia_script_guest::{
    ActionRejected, EntityId, InputActions, Module, ModuleDesc, MoveInput, Phase, PredictedActions,
    RunCtx, ScreenView, StartAction, describe_type, export_module, processor,
};
use engine::{CharacterMotion, Follow, NetConnection, NetOwner, NetPlayerJoined, NetPlayerLeft};
use serde::{Deserialize, Serialize};

/// A player's full health.
pub const FULL_HEALTH: i32 = 100;
/// Hits a husk takes.
pub const HUSK_HEALTH: i32 = 3;
/// The one predicted action.
pub const FIRE: &str = "fire";
/// How far a bolt reaches, in metres.
pub const BOLT_RANGE: f32 = 14.0;
/// How high above the ground bolts fly.
pub const BOLT_HEIGHT: Vec3 = Vec3::new(0.0, 0.8, 0.0);

/// A player's state. Only the server writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Fighter", default)]
#[serde(default)]
pub struct Fighter {
    /// Health left.
    #[reflect(replicated)]
    pub health: i32,
    /// Points.
    #[reflect(replicated)]
    pub score: u32,
    /// Ticks until they stand up again (0: they stand).
    #[reflect(replicated)]
    pub down: u32,
    /// Bolts that hit a husk.
    #[reflect(replicated(owner_only))]
    pub hits: u32,
    /// Bolts too late to be checked against what the player saw.
    #[reflect(replicated(owner_only))]
    pub late: u32,
}

impl Default for Fighter {
    fn default() -> Self {
        Self {
            health: FULL_HEALTH,
            score: 0,
            down: 0,
            hits: 0,
            late: 0,
        }
    }
}

/// What firing writes, on the player's own client too.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Weapon", default)]
#[serde(default)]
pub struct Weapon {
    /// Seconds until it can fire again. The tolerance lets the server miss a tick of input without
    /// a correction.
    #[reflect(replicated(owner_only, tolerance = 0.06))]
    pub cooldown: f32,
    /// Which way the player faces (level, length 1).
    #[reflect(replicated)]
    pub facing: Vec3,
    /// The bolt fired this tick, for the server's hit check.
    pub fired: Option<Vec3>,
}

impl Default for Weapon {
    fn default() -> Self {
        Self {
            cooldown: 0.0,
            facing: Vec3::NEG_Z,
            fired: None,
        }
    }
}

/// An enemy. Only the server writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Husk", default)]
#[serde(default)]
pub struct Husk {
    /// Hits it still takes.
    #[reflect(replicated)]
    pub health: i32,
    /// It is about to strike.
    #[reflect(replicated)]
    pub striking: bool,
    /// Ticks until it strikes, or until it may again.
    pub wait: u32,
}

impl Default for Husk {
    fn default() -> Self {
        Self {
            health: HUSK_HEALTH,
            striking: false,
            wait: 0,
        }
    }
}

/// Loot. Only the server hands it out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Ember", default)]
#[serde(default)]
pub struct Ember {
    /// Ticks it has been there.
    pub age: u32,
}

/// The yard: brings husks in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Arena", default)]
#[serde(default)]
pub struct Arena {
    /// Ticks until the next husk may come.
    pub wait: u32,
    /// Husks brought in so far.
    pub husks: u32,
}

/// The shape a client shows for an entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Look", default)]
#[serde(default)]
pub struct Look {
    /// The mesh (an asset reference).
    pub mesh: String,
    /// Its colour (players have their own).
    pub material: String,
    /// Width, height and depth in metres.
    pub size: Vec3,
    /// The entity that shows it (none: not made yet).
    pub body: Option<EntityId>,
    /// The colour it shows now.
    pub shown: String,
    /// The health shown last.
    pub health: i32,
    /// Ticks it still flashes.
    pub flash: u32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            mesh: "builtin:mesh/cube".into(),
            material: "builtin:material/default".into(),
            size: Vec3::ONE,
            body: None,
            shown: String::new(),
            health: 0,
            flash: 0,
        }
    }
}

/// Goes away after some ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Fades", default)]
pub struct Fades {
    /// Ticks left.
    pub ticks: u32,
}

/// A line of text on the screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Hud", default)]
pub struct Hud {
    /// What it says.
    pub line: HudLine,
}

/// The lines there are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.HudLine")]
pub enum HudLine {
    /// The connection.
    #[default]
    Connection,
    /// The player's own health and score.
    Me,
    /// Everyone's score.
    Team,
}

/// Server RPC on one's own character: pick up an ember within reach. It doesn't say which: the
/// server looks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Grab", rpc(server), default)]
pub struct Grab;

/// Multicast on whoever fired, raised by the predicted system: only for show. It holds nothing but
/// the input's own values, so that the client's copy and the server's are the same.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Bolt", rpc(multicast, unreliable), default)]
pub struct Bolt {
    /// The action's key.
    pub key: u32,
    /// Which way.
    pub aim: Vec3,
}

/// Server signal on a player, every tick: where they are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Where", default)]
pub struct Where {
    /// Their feet.
    pub at: Vec3,
    /// They stand.
    pub up: bool,
}

/// Server signal on whoever is hurt.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Hurt", default)]
pub struct Hurt {
    /// How much.
    pub amount: i32,
    /// By whom.
    pub by: Option<EntityId>,
}

/// Server signal on a player: points and health.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Reward", default)]
pub struct Reward {
    /// Points.
    pub score: u32,
    /// Health.
    pub health: i32,
}

/// Server signal, every tick there are any: how many husks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Husks", default)]
pub struct Husks {
    /// How many.
    pub count: u32,
}

/// Client signal, every tick on each player's character: what the HUD and the camera need.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Seen")]
pub struct Seen {
    /// Whose it is.
    pub player: u16,
    /// Their state.
    pub fighter: Fighter,
}

/// Client signal, every tick on one's own character.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Mine", default)]
pub struct Mine;

/// Client signal, every tick: how the connection stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "coop.Link", default)]
pub struct Link {
    /// The engine's word on it.
    pub now: NetConnection,
}

/// The level part of `v` at length 1, if it has one.
fn level(v: Vec3) -> Option<Vec3> {
    let flat = Vec3::new(v.x, 0.0, v.z);
    let length = flat.length();
    (length.is_finite() && length > 1e-3).then(|| flat / length)
}

/// The module.
pub struct Coop;

impl Module for Coop {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "coop".into(),
            version: 1,
            types: vec![describe_type::<HudLine>()],
            components: vec![
                describe_type::<Fighter>(),
                describe_type::<Weapon>(),
                describe_type::<Husk>(),
                describe_type::<Ember>(),
                describe_type::<Arena>(),
                describe_type::<Look>(),
                describe_type::<Fades>(),
                describe_type::<Hud>(),
            ],
            signals: vec![
                describe_type::<Grab>(),
                describe_type::<Bolt>(),
                describe_type::<Where>(),
                describe_type::<Hurt>(),
                describe_type::<Reward>(),
                describe_type::<Husks>(),
                describe_type::<Seen>(),
                describe_type::<Mine>(),
                describe_type::<Link>(),
            ],
            traits: Vec::new(),
            processors: [server_side(), predicted_side(), client_side()].concat(),
            ..Default::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "coop.host" => server::host(ctx),
            "coop.leave" => server::leave(ctx),
            "coop.hits" => server::hits(ctx),
            "coop.fighters" => server::fighters(ctx),
            "coop.husks" => server::husks(ctx),
            "coop.embers" => server::embers(ctx),
            "coop.fire" => predicted::fire(ctx),
            "coop.steer" => client::steer(ctx),
            "coop.follow" => client::follow(ctx),
            "coop.players" => client::players(ctx),
            "coop.enemies" => client::enemies(ctx),
            "coop.loot" => client::loot(ctx),
            "coop.bolts" => client::bolts(ctx),
            "coop.fades" => client::fades(ctx),
            "coop.link" => client::link(ctx),
            "coop.hud" => client::hud(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

type Processors = Vec<concordia_script_guest::protocol::ProcessorDesc>;

fn server_side() -> Processors {
    vec![
        processor("coop.host", Phase::PrePhysics)
            .writes::<Arena>()
            .receives::<NetPlayerJoined>()
            .receives::<Where>()
            .receives::<Husks>()
            .server_only()
            .build(),
        processor("coop.leave", Phase::PrePhysics)
            .with::<Fighter>()
            .reads::<NetOwner>()
            .receives::<NetPlayerLeft>()
            .server_only()
            .build(),
        processor("coop.hits", Phase::PostPhysics)
            .reads::<Weapon>()
            .reads::<Transform>()
            .reads::<NetOwner>()
            .writes::<Fighter>()
            .looks_up::<Husk>()
            .after("coop.fire")
            .server_only()
            .build(),
        processor("coop.fighters", Phase::PostPhysics)
            .writes::<Fighter>()
            .reads::<Transform>()
            .reads::<NetOwner>()
            .receives::<Hurt>()
            .receives::<Reward>()
            .after("coop.hits")
            .server_only()
            .build(),
        processor("coop.husks", Phase::PostPhysics)
            .writes::<Husk>()
            .writes::<CharacterMotion>()
            .reads::<Transform>()
            .receives::<Hurt>()
            .receives::<Where>()
            .after("coop.hits")
            .server_only()
            .build(),
        processor("coop.embers", Phase::PostPhysics)
            .writes::<Ember>()
            .reads::<Transform>()
            .receives::<Grab>()
            .receives::<Where>()
            .server_only()
            .build(),
    ]
}

fn predicted_side() -> Processors {
    vec![
        processor("coop.fire", Phase::PostPhysics)
            .writes::<Weapon>()
            .writes::<PredictedActions>()
            .reads::<Fighter>()
            .receives::<StartAction>()
            .receives::<MoveInput>()
            .predicted()
            .build(),
    ]
}

fn client_side() -> Processors {
    vec![
        processor("coop.steer", Phase::PrePhysics)
            .reads::<NetOwner>()
            .reads::<InputActions>()
            .reads::<ScreenView>()
            .reads::<Transform>()
            .reads::<Weapon>()
            .reads::<Fighter>()
            .reads::<PredictedActions>()
            .receives::<Link>()
            .after("input.actions")
            .after("coop.link")
            .client_only()
            .build(),
        processor("coop.follow", Phase::PostPhysics)
            .writes::<Follow>()
            .receives::<Mine>()
            .client_only()
            .build(),
        processor("coop.players", Phase::PostPhysics)
            .writes::<Look>()
            .reads::<Fighter>()
            .reads::<Weapon>()
            .reads::<NetOwner>()
            .after("coop.fire")
            .client_only()
            .build(),
        processor("coop.enemies", Phase::PostPhysics)
            .writes::<Look>()
            .reads::<Husk>()
            .client_only()
            .build(),
        processor("coop.loot", Phase::PostPhysics)
            .writes::<Look>()
            .with::<Ember>()
            .client_only()
            .build(),
        processor("coop.bolts", Phase::PostPhysics)
            .reads::<Transform>()
            .with::<Fighter>()
            .receives::<Bolt>()
            .client_only()
            .build(),
        processor("coop.fades", Phase::PostPhysics)
            .writes::<Fades>()
            .client_only()
            .build(),
        processor("coop.link", Phase::PrePhysics)
            .reads::<NetConnection>()
            .client_only()
            .build(),
        processor("coop.hud", Phase::FrameEnd)
            .reads::<Hud>()
            .writes::<UiText>()
            .receives::<Link>()
            .receives::<Seen>()
            .receives::<Mine>()
            .receives::<ActionRejected>()
            .client_only()
            .build(),
    ]
}

export_module!(Coop);
