//! Actors as the player sees them: bodies of plain shapes, and actions that only show.

use concordia_core::math::Vec3;
use concordia_script_guest::scene::{MeshRenderer, Parent, Transform};
use concordia_script_guest::{EntityId, RunCtx, value};
use serde_json::{Value, json};

use crate::engine::{ActAborted, ActDone, ActStarted};
use crate::{Count, Everyone, Fades, Look, Nudge, Where};

/// Ticks an action shows.
const ACT_TICKS: u32 = 30;
/// How much an actor swells meanwhile.
const SWELL: f32 = 1.35;
/// The colour of an action, and of the nose that shows where someone faces.
const STRIKE: &str = "asset:01a30f00-92a4-747d-a5c1-f56bd216fb71";
const NOSE: &str = "asset:01a30f00-b5c3-77f8-8140-ca9f6bd6eed6";
/// How fast a nudge starts (m/s).
const NUDGE: f32 = 4.0;

/// The change to `ai.Agent` for a mind that is off or on, and frightened or not.
pub(crate) fn agent(mindless: bool, frightened: bool) -> Value {
    let variants: &[&str] = if frightened { &["frightened"] } else { &[] };
    json!({ "enabled": !mindless, "variants": variants })
}

/// Gives newcomers a body, shows actions and answers them, and switches everyone.
pub(crate) fn show(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let mut looks: Vec<Look> = ctx.read()?;
    let transforms: Vec<Transform> = ctx.read()?;
    let player = ctx.signals::<Where>()?.into_iter().last();
    let started = ctx.signals::<ActStarted>()?;
    let aborted = ctx.signals::<ActAborted>()?;
    let everyone = ctx.signals::<Everyone>()?.into_iter().last();
    let is_player = |id: EntityId| player.is_some_and(|(p, _)| p == id);
    for (i, look) in looks.iter_mut().enumerate() {
        let id = ids[i];
        if look.body.is_none() {
            look.body = Some(dress(ctx, id, look)?);
        }
        if let Some((_, all)) = everyone.filter(|_| !is_player(id)) {
            if all.leave {
                ctx.despawn_tree(id);
                continue;
            }
            ctx.patch(id, "ai.Agent", &agent(all.mindless, all.frightened))?;
        }
        if aborted
            .iter()
            .any(|(a, s)| *a == id && look.act == Some(s.act))
        {
            finish(ctx, look)?;
        }
        if look.act.is_some() {
            look.ticks_left = look.ticks_left.saturating_sub(1);
            if let (0, Some(act)) = (look.ticks_left, look.act) {
                ctx.signal(id, &ActDone { act, success: true })?;
                finish(ctx, look)?;
            }
        }
        for (_, start) in started.iter().filter(|(a, _)| *a == id) {
            look.act = Some(start.act);
            look.ticks_left = ACT_TICKS;
            swell(ctx, look, SWELL, STRIKE)?;
            if let Some((p, at)) = player.filter(|(p, _)| start.target == Some(*p)) {
                nudge(ctx, p, at.at - transforms[i].translation)?;
            }
        }
    }
    let actors = ids.iter().filter(|id| !is_player(**id)).count() as u32;
    if let Some(first) = ids.first().filter(|_| actors > 0) {
        ctx.signal(*first, &Count { actors })?;
    }
    ctx.write(&looks)
}

/// A shape standing on `id`'s feet, with a nose that shows where it faces.
fn dress(ctx: &mut RunCtx<'_>, id: EntityId, look: &Look) -> Result<EntityId, String> {
    let body = ctx.spawn_actor(vec![
        value(&Parent(id))?,
        value(&MeshRenderer::new(&look.mesh, &look.material))?,
        value(&standing(look.size, 1.0))?,
    ]);
    let nose = Transform {
        translation: Vec3::new(0.0, look.size.y * 0.8, look.size.z * 0.5),
        scale: Vec3::new(look.size.x * 0.35, 0.15, 0.3),
        ..Transform::default()
    };
    ctx.spawn(vec![
        value(&Parent(id))?,
        value(&MeshRenderer::new("builtin:mesh/cube", NOSE))?,
        value(&nose)?,
    ]);
    Ok(body)
}

/// A shape of `size`, `swell` times as big, with its foot on the ground.
fn standing(size: Vec3, swell: f32) -> Transform {
    Transform {
        translation: Vec3::new(0.0, size.y * swell / 2.0, 0.0),
        scale: size * swell,
        ..Transform::default()
    }
}

fn finish(ctx: &mut RunCtx<'_>, look: &mut Look) -> Result<(), String> {
    look.act = None;
    let material = look.material.clone();
    swell(ctx, look, 1.0, &material)
}

fn swell(ctx: &mut RunCtx<'_>, look: &Look, by: f32, material: &str) -> Result<(), String> {
    let Some(body) = look.body else {
        return Ok(());
    };
    ctx.insert(body, &standing(look.size, by))?;
    ctx.patch(body, "MeshRenderer", &json!({ "material": material }))
}

fn nudge(ctx: &mut RunCtx<'_>, player: EntityId, away: Vec3) -> Result<(), String> {
    let away = Vec3::new(away.x, 0.0, away.z);
    let push = away / away.length().max(0.01) * NUDGE;
    ctx.signal(player, &Nudge { push })
}

/// Takes away what has faded.
pub(crate) fn fade(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let mut fades: Vec<Fades> = ctx.read()?;
    for (id, fade) in ids.iter().zip(&mut fades) {
        fade.ticks = fade.ticks.saturating_sub(1);
        if fade.ticks == 0 {
            ctx.despawn(*id);
        }
    }
    ctx.write(&fades)
}
