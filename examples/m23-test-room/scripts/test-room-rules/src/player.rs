//! The player: walking, the keys, the two cameras and the status line.

use concordia_core::math::{Quat, Vec3};
use concordia_script_guest::math::{atan2f, cosf, sinf};
use concordia_script_guest::scene::Transform;
use concordia_script_guest::ui::UiText;
use concordia_script_guest::{ActionValue, EntityId, InputActions, RunCtx};
use serde_json::json;

use crate::engine::{Called, CharacterMotion, Noise};
use crate::{Count, Everyone, Nudge, Walker, Where, toward, yaw};

/// Metres a second.
const SPEED: f32 = 5.0;
/// Radians a second the player turns with the camera behind them.
const TURN: f32 = 2.8;
/// The share of a nudge left after each tick.
const NUDGE_LEFT: f32 = 0.88;
/// How far a loud noise and the dinner bell carry, in metres.
const LOUD: f32 = 30.0;
/// How far from the middle actors may arrive, in metres.
const INSIDE: f32 = 23.0;
/// The high camera, from the player.
const HIGH: Vec3 = Vec3::new(0.0, 17.0, 13.0);
/// The camera behind: metres back and up, and radians down.
const BEHIND: (f32, f32, f32) = (5.0, 3.0, 0.3);

/// How many of which kinds each key brings.
const BRINGS: [(&str, &[(&str, u32)]); 7] = [
    ("swarmers", &[("swarmer", 3)]),
    ("brute", &[("brute", 1)]),
    ("archer", &[("archer", 1)]),
    ("caller", &[("caller", 1)]),
    ("guard", &[("guard", 1)]),
    ("goat", &[("goat", 1)]),
    (
        "fifty",
        &[("swarmer", 30), ("brute", 8), ("archer", 8), ("caller", 4)],
    ),
];

fn pressed(input: &InputActions, action: &str) -> bool {
    input.states.get(action).is_some_and(|s| s.just_pressed)
}

fn axis(input: &InputActions) -> (f32, f32) {
    match input.states.get("walk").map(|s| s.value) {
        Some(ActionValue::Axis2d(v)) => (v.x, v.y),
        _ => (0.0, 0.0),
    }
}

/// Walks the player: as seen from above, or turning and stepping with the camera behind them.
pub(crate) fn walk(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let mut walkers: Vec<Walker> = ctx.read()?;
    let inputs: Vec<InputActions> = ctx.read()?;
    let mut transforms: Vec<Transform> = ctx.read()?;
    let mut motions: Vec<CharacterMotion> = ctx.read()?;
    let nudges = ctx.signals::<Nudge>()?;
    for (i, walker) in walkers.iter_mut().enumerate() {
        for (_, nudge) in nudges.iter().filter(|(id, _)| *id == ids[i]) {
            walker.push = nudge.push;
        }
        let (x, y) = axis(&inputs[i]);
        let mut step = Vec3::new(x, 0.0, -y);
        if walker.behind {
            walker.yaw -= x * TURN * ctx.dt();
            step = toward(walker.yaw) * y;
        } else if step != Vec3::ZERO {
            walker.yaw = atan2f(step.x, step.z);
        }
        let step = step / step.length().max(1.0);
        motions[i].velocity = step * SPEED + walker.push;
        walker.push *= NUDGE_LEFT;
        if walker.push.length() < 0.1 {
            walker.push = Vec3::ZERO;
        }
        transforms[i].rotation = yaw(walker.yaw);
        let now = Where {
            at: transforms[i].translation,
            yaw: walker.yaw,
            behind: walker.behind,
            mindless: walker.mindless,
            frightened: walker.frightened,
        };
        ctx.signal(ids[i], &now)?;
    }
    ctx.write(&walkers)?;
    ctx.write(&transforms)?;
    ctx.write(&motions)
}

/// Does what each key says.
pub(crate) fn keys(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let mut walkers: Vec<Walker> = ctx.read()?;
    let inputs: Vec<InputActions> = ctx.read()?;
    let transforms: Vec<Transform> = ctx.read()?;
    for (i, walker) in walkers.iter_mut().enumerate() {
        let (input, at) = (&inputs[i], transforms[i].translation);
        for (_, kinds) in BRINGS.iter().filter(|(key, _)| pressed(input, key)) {
            bring(ctx, kinds, walker, at)?;
        }
        if pressed(input, "camera") {
            walker.behind = !walker.behind;
        }
        switch(ctx, input, ids[i], walker)?;
        if pressed(input, "noise") {
            bang(ctx, at)?;
        }
        if pressed(input, "bell") {
            let bell = Called {
                topic: "dinner".into(),
                range: LOUD,
                ..Called::default()
            };
            ctx.signal(ids[i], &bell)?;
        }
        if pressed(input, "danger") {
            let there = at + toward(walker.yaw) * 4.0;
            let danger = ctx.spawn_template("danger");
            ctx.patch(danger, "Transform", &json!({ "translation": there }))?;
        }
    }
    ctx.write(&walkers)
}

/// Minds off or on, fear on or off, or everyone out.
fn switch(
    ctx: &mut RunCtx<'_>,
    input: &InputActions,
    player: EntityId,
    walker: &mut Walker,
) -> Result<(), String> {
    let (think, frighten) = (pressed(input, "think"), pressed(input, "frighten"));
    let leave = pressed(input, "clear");
    if !(think || frighten || leave) {
        return Ok(());
    }
    walker.mindless ^= think;
    walker.frightened ^= frighten;
    let everyone = Everyone {
        mindless: walker.mindless,
        frightened: walker.frightened,
        leave,
    };
    ctx.signal(player, &everyone)
}

/// Brings actors in around the player, facing them.
fn bring(
    ctx: &mut RunCtx<'_>,
    kinds: &[(&str, u32)],
    walker: &Walker,
    player: Vec3,
) -> Result<(), String> {
    for (kind, count) in kinds {
        for _ in 0..*count {
            let at = arrival(ctx, player, kind)?;
            let actor = ctx.spawn_template(kind);
            let to = player - at;
            let place = json!({ "translation": at, "rotation": yaw(atan2f(to.x, to.z)) });
            ctx.patch(actor, "Transform", &place)?;
            let agent = crate::actors::agent(walker.mindless, walker.frightened);
            ctx.patch(actor, "ai.Agent", &agent)?;
        }
    }
    Ok(())
}

/// Somewhere to walk near the player: friends come in closer than the others.
fn arrival(ctx: &mut RunCtx<'_>, player: Vec3, kind: &str) -> Result<Vec3, String> {
    let (near, far) = match kind {
        "guard" | "goat" => (4.0, 7.0),
        _ => (9.0, 16.0),
    };
    let mut there = player;
    for _ in 0..8 {
        let (turn, out) = (ctx.rng().next_f32(), ctx.rng().next_f32());
        let far = near + out * (far - near);
        there = player + toward(turn * std::f32::consts::TAU) * far;
        if there.x.abs().max(there.z.abs()) < INSIDE {
            break;
        }
    }
    there = there.clamp(Vec3::splat(-INSIDE), Vec3::splat(INSIDE));
    Ok(ctx.project_point_to_navigation(there)?.unwrap_or(there))
}

/// A loud noise, from something of its own side.
fn bang(ctx: &mut RunCtx<'_>, at: Vec3) -> Result<(), String> {
    let at = at + Vec3::new(0.0, 2.2, 0.0);
    let bang = ctx.spawn_template("bang");
    ctx.patch(bang, "Transform", &json!({ "translation": at }))?;
    let noise = Noise {
        position: at.to_array(),
        radius: LOUD,
        loudness: 1.0,
    };
    ctx.signal(bang, &noise)
}

fn pitch(down: f32) -> Quat {
    Quat::from_xyzw(sinf(-down / 2.0), 0.0, 0.0, cosf(down / 2.0))
}

/// Keeps the camera on the player: high above, or behind them.
pub(crate) fn follow(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let Some((_, player)) = ctx.signals::<Where>()?.into_iter().last() else {
        return Ok(());
    };
    let mut cameras: Vec<Transform> = ctx.read()?;
    for camera in &mut cameras {
        if player.behind {
            let (back, up, down) = BEHIND;
            let from = toward(player.yaw) * -back + Vec3::new(0.0, up, 0.0);
            camera.translation = player.at + from;
            // A camera looks along its own −Z.
            camera.rotation = yaw(player.yaw + std::f32::consts::PI) * pitch(down);
        } else {
            camera.translation = player.at + HIGH;
            camera.rotation = pitch(atan2f(HIGH.y, HIGH.z));
        }
    }
    ctx.write(&cameras)
}

/// Says how many actors there are and what is switched.
pub(crate) fn status(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let actors = ctx
        .signals::<Count>()?
        .last()
        .map_or(0, |(_, count)| count.actors);
    let player = ctx.signals::<Where>()?.last().map(|(_, w)| *w);
    let player = player.unwrap_or_default();
    let mut line = match actors {
        0 => "Nobody here: press a number".to_owned(),
        n => format!("Actors: {n}"),
    };
    if player.mindless {
        line.push_str("   minds off");
    }
    if player.frightened {
        line.push_str("   frightened");
    }
    let mut texts: Vec<UiText> = ctx.read()?;
    for text in &mut texts {
        if let Some(run) = text.runs.first_mut() {
            run.text.clone_from(&line);
        }
    }
    ctx.write(&texts)
}
