//! The player: walking, blows, the dodge, the scenario keys, the camera and the status line.

use concordia_core::math::Vec3;
use concordia_script_guest::math::atan2f;
use concordia_script_guest::scene::Transform;
use concordia_script_guest::ui::UiText;
use concordia_script_guest::{ActionValue, InputActions, RunCtx};

use crate::engine::CharacterMotion;
use crate::scenarios::{self, START};
use crate::{Fighter, Stage, Swing, Tally, Walker, Where, pitch, toward, yaw};

/// Metres a second, walking, while a blow is under way, and in a dodge.
const SPEED: f32 = 5.0;
const SPEED_IN_BLOW: f32 = 1.5;
const SPEED_IN_DODGE: f32 = 12.0;
/// Ticks a dodge lasts, and until the next.
const DODGE: u32 = 14;
const DODGE_AGAIN: u32 = 45;
/// The camera, from the player.
const HIGH: Vec3 = Vec3::new(0.0, 15.0, 11.0);

fn pressed(input: &InputActions, action: &str) -> bool {
    input.states.get(action).is_some_and(|s| s.just_pressed)
}

fn wanted(input: &InputActions) -> Vec3 {
    match input.states.get("walk").map(|s| s.value) {
        Some(ActionValue::Axis2d(v)) => {
            let way = Vec3::new(v.x, 0.0, -v.y);
            way / way.length().max(1.0)
        }
        _ => Vec3::ZERO,
    }
}

/// Walks, dodges and starts blows, and starts a scenario when its key is pressed.
pub(crate) fn walk(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let mut walkers: Vec<Walker> = ctx.read()?;
    let inputs: Vec<InputActions> = ctx.read()?;
    let fighters: Vec<Fighter> = ctx.read()?;
    let mut transforms: Vec<Transform> = ctx.read()?;
    let mut motions: Vec<CharacterMotion> = ctx.read()?;
    for (i, walker) in walkers.iter_mut().enumerate() {
        let (input, me) = (&inputs[i], &fighters[i]);
        if choose(input, walker) {
            scenarios::begin(ctx, ids[i], walker)?;
            transforms[i].translation = START;
            walker.yaw = std::f32::consts::PI;
        }
        let stands = me.fallen.is_none();
        let way = if stands { wanted(input) } else { Vec3::ZERO };
        if stands {
            dodge(input, walker, way);
            swing(ctx, ids[i], input, walker, me)?;
        }
        motions[i].velocity = velocity(walker, me, way);
        transforms[i].rotation = yaw(walker.yaw);
        let now = Where {
            at: transforms[i].translation,
            dodging: walker.dodging > 0,
            hard: walker.hard,
            scenario: walker.scenario.clone(),
        };
        ctx.signal(ids[i], &now)?;
    }
    ctx.write(&walkers)?;
    ctx.write(&transforms)?;
    ctx.write(&motions)
}

/// Reads the scenario keys; whether one starts.
fn choose(input: &InputActions, walker: &mut Walker) -> bool {
    if let Some(name) = scenarios::names().find(|name| pressed(input, name)) {
        name.clone_into(&mut walker.scenario);
        return true;
    }
    let hard = pressed(input, "hard");
    walker.hard ^= hard;
    !walker.scenario.is_empty() && (hard || pressed(input, "again"))
}

fn dodge(input: &InputActions, walker: &mut Walker, way: Vec3) {
    walker.dodging = walker.dodging.saturating_sub(1);
    walker.tired = walker.tired.saturating_sub(1);
    if walker.tired == 0 && pressed(input, "dodge") {
        walker.dodge_way = match way.length() {
            l if l > 0.1 => way / l,
            _ => toward(walker.yaw) * -1.0,
        };
        walker.dodging = DODGE;
        walker.tired = DODGE_AGAIN;
    }
}

fn swing(
    ctx: &mut RunCtx<'_>,
    id: concordia_script_guest::EntityId,
    input: &InputActions,
    walker: &Walker,
    me: &Fighter,
) -> Result<(), String> {
    if me.blow.is_some() || walker.dodging > 0 {
        return Ok(());
    }
    let action = ["heavy", "quick"].into_iter().find(|a| pressed(input, a));
    let Some(action) = action else {
        return Ok(());
    };
    let swing = Swing {
        action: action.into(),
        yaw: walker.yaw,
    };
    ctx.signal(id, &swing)
}

/// How they move now, and turns them that way. A blow keeps the way it was aimed.
fn velocity(walker: &mut Walker, me: &Fighter, way: Vec3) -> Vec3 {
    if walker.dodging > 0 {
        return walker.dodge_way * SPEED_IN_DODGE;
    }
    if let Some(blow) = &me.blow {
        walker.yaw = atan2f(blow.aim.x, blow.aim.z);
        let slowed = blow.stage != Stage::Recover || blow.left > 4;
        return way * if slowed { SPEED_IN_BLOW } else { SPEED };
    }
    if way != Vec3::ZERO {
        walker.yaw = atan2f(way.x, way.z);
    }
    way * SPEED
}

/// Keeps the camera high above the player.
pub(crate) fn follow(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let Some((_, player)) = ctx.signals::<Where>()?.into_iter().last() else {
        return Ok(());
    };
    let mut cameras: Vec<Transform> = ctx.read()?;
    for camera in &mut cameras {
        camera.translation = player.at + HIGH;
        camera.rotation = pitch(-atan2f(HIGH.y, HIGH.z));
    }
    ctx.write(&cameras)
}

/// Says how the fight goes.
pub(crate) fn status(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let Some((_, player)) = ctx.signals::<Where>()?.into_iter().last() else {
        return Ok(());
    };
    let tally = ctx.signals::<Tally>()?.last().map(|(_, t)| *t);
    let line = line(&player, tally.unwrap_or_default());
    let mut texts: Vec<UiText> = ctx.read()?;
    for text in &mut texts {
        if let Some(run) = text.runs.first_mut() {
            run.text.clone_from(&line);
        }
    }
    ctx.write(&texts)
}

fn line(player: &Where, tally: Tally) -> String {
    let level = if player.hard { "hard" } else { "normal" };
    if player.scenario.is_empty() {
        return format!("Press a number to start   ({level})");
    }
    if tally.health <= 0.0 {
        return format!("You fell: R tries again   ({level})");
    }
    if tally.foes == 0 {
        return format!("You won: R plays it again   ({level})");
    }
    let mut line = format!("Health {:.0}   foes {}", tally.health, tally.foes);
    if tally.boss > 0.0 {
        line.push_str(&format!("   boss {:.0}%", tally.boss * 100.0));
    }
    format!("{line}   ({level})")
}
