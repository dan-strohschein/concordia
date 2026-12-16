//! The Godot sample's GDScripts translated with the 5.7 workflow (M5 5.8), as the native module
//! `grove`: [`pickup`], [`mover`], [`door`] and the [`game_state`] autoload. Each component is
//! attached through its translation unit's binding when the sample is imported.

pub mod door;
pub mod engine;
pub mod game_state;
pub mod godot;
pub mod mover;
pub mod pickup;
pub mod pose;
pub mod sound;

use concordia_script_guest::{
    Module, ModuleDesc, Phase, RunCtx, describe_type, export_module, processor,
};

use door::{Door, Opened};
use engine::{AudioEmitter, CharacterMotion, ContactBegan, InputActions, Transform};
use game_state::{AddScore, GameState, ScoreChanged};
use mover::Mover;
use pickup::{Collected, Pickup};
use pose::Pose;
use sound::Play;

/// The module.
pub struct GroveModule;

impl Module for GroveModule {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "grove".into(),
            version: 1,
            types: Vec::new(),
            components: vec![
                describe_type::<Pickup>(),
                describe_type::<Mover>(),
                describe_type::<Door>(),
                describe_type::<GameState>(),
                describe_type::<Pose>(),
            ],
            signals: vec![
                describe_type::<AddScore>(),
                describe_type::<ScoreChanged>(),
                describe_type::<Collected>(),
                describe_type::<Opened>(),
                describe_type::<Play>(),
            ],
            traits: Vec::new(),
            processors: vec![
                // Godot runs `_physics_process` before the physics step, and delivers the step's
                // `body_entered` at the next one: the engine's next-tick `ContactBegan`.
                processor("grove.mover", Phase::PrePhysics)
                    .writes::<Mover>()
                    .reads::<InputActions>()
                    .writes::<CharacterMotion>()
                    .after("input.actions")
                    .after("nav.follow")
                    .build(),
                processor("grove.pickup", Phase::PrePhysics)
                    .writes::<Pickup>()
                    .receives::<ContactBegan>()
                    .build(),
                processor("grove.door", Phase::PrePhysics)
                    .writes::<Door>()
                    .receives::<ContactBegan>()
                    .build(),
                processor("grove.game_state", Phase::PrePhysics)
                    .writes::<GameState>()
                    .receives::<AddScore>()
                    .build(),
                processor("grove.sound", Phase::PrePhysics)
                    .writes::<AudioEmitter>()
                    .receives::<Play>()
                    .build(),
                // The gem's and the hinge's poses, set in PrePhysics (applied at its end), reach
                // their transforms before the step, as Godot's property writes do.
                processor("grove.pose", Phase::Physics)
                    .reads::<Pose>()
                    .writes::<Transform>()
                    .before("physics.step")
                    .build(),
            ],
            ..Default::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "grove.mover" => mover::run(ctx),
            "grove.pickup" => pickup::run(ctx),
            "grove.door" => door::run(ctx),
            "grove.game_state" => game_state::run(ctx),
            "grove.sound" => sound::run(ctx),
            "grove.pose" => pose::run(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

export_module!(GroveModule);
