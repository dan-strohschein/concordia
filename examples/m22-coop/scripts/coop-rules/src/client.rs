//! What only a player's own machine does: keys, the camera, shapes and text.

use std::f32::consts::FRAC_PI_2;

use concordia_core::math::{Quat, Vec3};
use concordia_script_guest::math::{atan2f, cosf, sinf};
use concordia_script_guest::scene::{MeshRenderer, Parent, Transform};
use concordia_script_guest::ui::UiText;
use concordia_script_guest::{
    ActionRejected, ActionValue, EntityId, InputActions, MoveInput, PredictedActions, QueryFilter,
    QueryShape, RunCtx, ScreenView, StartAction, value,
};
use serde_json::json;

use crate::engine::{ConnectionState, Follow, NetConnection, NetOwner};
use crate::{
    BOLT_HEIGHT, BOLT_RANGE, Bolt, FIRE, Fades, Fighter, Grab, Hud, HudLine, Husk, Link, Look,
    Mine, Seen, Weapon, level,
};

/// The players' colours, by number.
const PLAYERS: [&str; 4] = [
    "asset:01a30f10-9a63-770b-965d-0cce1e29febe",
    "asset:01a30f10-cac2-7195-9649-1c8e2339afa8",
    "asset:01a30f10-7ce3-7d10-93be-5063b8398baa",
    "asset:01a30f10-94f5-7083-b658-ab5d1d1deb1a",
];
/// Their names on the screen.
const NAMES: [&str; 4] = ["Blue", "Orange", "Green", "Violet"];
/// A player who is down.
const FALLEN: &str = "asset:01a30f10-7b31-7fc1-8d45-aa1005d18dc4";
/// The part of a player that shows where they face.
const NOSE: &str = "asset:01a30f10-c64d-7924-89b1-dcfc9472045a";
/// A husk just hit, and one about to strike.
const HURT: &str = "asset:01a30f10-0b4b-781c-89d6-3e76ac952744";
const STRIKING: &str = "asset:01a30f10-104c-7105-bc28-2ee860cb8f3a";
/// A bolt.
const BOLT: &str = "asset:01a30f10-5fd5-7275-9ab6-1fff5a363212";
/// Ticks a hit flashes, and a bolt shows.
const FLASH: u32 = 8;
const BOLT_TICKS: u32 = 7;

/// Turns this player's keys and pointer into inputs for their own character. It works with
/// `[net.prediction]` on or off: off, the character moves once the server has the input.
pub(crate) fn steer(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let link = ctx.signals::<Link>()?.into_iter().last();
    let Some(me) = link.and_then(|(_, link)| link.now.player) else {
        return Ok(());
    };
    let ids = ctx.ids().to_vec();
    let owners: Vec<NetOwner> = ctx.read()?;
    let inputs: Vec<InputActions> = ctx.read()?;
    let views: Vec<ScreenView> = ctx.read()?;
    let transforms: Vec<Transform> = ctx.read()?;
    let weapons: Vec<Weapon> = ctx.read()?;
    let fighters: Vec<Fighter> = ctx.read()?;
    let actions: Vec<PredictedActions> = ctx.read()?;
    for (i, &id) in ids.iter().enumerate() {
        if owners[i].player != me {
            continue;
        }
        let direction = walk(&inputs[i]);
        let step = MoveInput {
            direction,
            jump: false,
        };
        ctx.signal(id, &step)?;
        ctx.signal(id, &Mine)?;
        if fighters[i].down > 0 {
            continue;
        }
        let state = |name: &str| inputs[i].states.get(name);
        // It is less by a tick when the bolt is asked for.
        let ready = weapons[i].cooldown <= ctx.dt();
        if ready && state("fire").is_some_and(|s| s.pressed || s.just_pressed) {
            let aim = aim(&views[i], transforms[i].translation).or(level(direction));
            let fire = StartAction {
                action: FIRE.into(),
                key: actions[i].next_key(),
                aim: aim.unwrap_or(weapons[i].facing),
            };
            ctx.signal(id, &fire)?;
        }
        if state("grab").is_some_and(|s| s.just_pressed) {
            ctx.signal(id, &Grab)?;
        }
    }
    Ok(())
}

fn walk(input: &InputActions) -> Vec3 {
    match input.states.get("walk").map(|s| s.value) {
        Some(ActionValue::Axis2d(v)) => Vec3::new(v.x, 0.0, -v.y),
        _ => Vec3::ZERO,
    }
}

/// From the player to what the pointer is over, at the height bolts fly (none without a pointer).
fn aim(view: &ScreenView, at: Vec3) -> Option<Vec3> {
    let ray = view.pointer_ray()?;
    let height = at.y + BOLT_HEIGHT.y;
    let along = (height - ray.origin().y) / ray.dir().y;
    (along > 0.0).then(|| level(ray.origin() + ray.dir() * along - at))?
}

/// Points the camera's `Follow` at this player's own character.
pub(crate) fn follow(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let Some((mine, _)) = ctx.signals::<Mine>()?.into_iter().last() else {
        return Ok(());
    };
    let mut cameras: Vec<Follow> = ctx.read()?;
    if cameras.iter().all(|c| c.target == Some(mine)) {
        return Ok(());
    }
    for camera in &mut cameras {
        camera.target = Some(mine);
    }
    ctx.write(&cameras)
}

fn yaw(way: Vec3) -> Quat {
    let half = atan2f(way.x, way.z) / 2.0;
    Quat::from_xyzw(0.0, sinf(half), 0.0, cosf(half))
}

/// A shape of `size` standing on the ground, turned to `way`.
fn standing(size: Vec3, way: Vec3) -> Transform {
    Transform {
        translation: Vec3::new(0.0, size.y / 2.0, 0.0),
        rotation: yaw(way),
        scale: size,
    }
}

/// The same lying on its back.
fn lying(size: Vec3, way: Vec3) -> Transform {
    let quarter = FRAC_PI_2 / 2.0;
    let back = Quat::from_xyzw(-sinf(quarter), 0.0, 0.0, cosf(quarter));
    Transform {
        translation: Vec3::new(0.0, size.z / 2.0, 0.0),
        rotation: yaw(way) * back,
        scale: size,
    }
}

/// Shows `look` on `id` in `material`; returns the shape and whether it is new.
fn show(
    ctx: &mut RunCtx<'_>,
    id: EntityId,
    look: &mut Look,
    material: &str,
    place: &Transform,
) -> Result<(EntityId, bool), String> {
    if let Some(body) = look.body {
        ctx.insert(body, place)?;
        if look.shown != material {
            material.clone_into(&mut look.shown);
            ctx.patch(body, "MeshRenderer", &json!({ "material": material }))?;
        }
        return Ok((body, false));
    }
    let body = ctx.spawn_actor(vec![
        value(&Parent(id))?,
        value(&MeshRenderer::new(&look.mesh, material))?,
        value(place)?,
    ]);
    look.body = Some(body);
    material.clone_into(&mut look.shown);
    Ok((body, true))
}

/// Notes the health shown; true while a loss of it flashes.
fn flashes(look: &mut Look, health: i32) -> bool {
    look.flash = match health < look.health {
        true => FLASH,
        false => look.flash.saturating_sub(1),
    };
    look.health = health;
    look.flash > 0
}

/// Shapes players: their colour, where they face, white when hurt, and on their back when down.
pub(crate) fn players(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let mut looks: Vec<Look> = ctx.read()?;
    let fighters: Vec<Fighter> = ctx.read()?;
    let weapons: Vec<Weapon> = ctx.read()?;
    let owners: Vec<NetOwner> = ctx.read()?;
    for (i, look) in looks.iter_mut().enumerate() {
        let (fighter, player) = (fighters[i], owners[i].player);
        let colour = PLAYERS[usize::from(player) % PLAYERS.len()];
        let hurt = flashes(look, fighter.health);
        let (material, place) = match (fighter.down > 0, hurt) {
            (true, _) => (FALLEN, lying(look.size, weapons[i].facing)),
            (false, true) => (HURT, standing(look.size, weapons[i].facing)),
            (false, false) => (colour, standing(look.size, weapons[i].facing)),
        };
        let (body, new) = show(ctx, ids[i], look, material, &place)?;
        if new {
            nose(ctx, body)?;
        }
        ctx.signal(ids[i], &Seen { player, fighter })?;
    }
    ctx.write(&looks)
}

/// The nose, in its body's own measure.
fn nose(ctx: &mut RunCtx<'_>, body: EntityId) -> Result<(), String> {
    let place = Transform {
        translation: Vec3::new(0.0, 0.25, 0.7),
        scale: Vec3::new(0.35, 0.12, 0.9),
        ..Transform::default()
    };
    ctx.spawn(vec![
        value(&Parent(body))?,
        value(&MeshRenderer::new("builtin:mesh/cube", NOSE))?,
        value(&place)?,
    ]);
    Ok(())
}

/// Shapes husks: white when hit, glowing red and swollen before a strike.
pub(crate) fn enemies(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let mut looks: Vec<Look> = ctx.read()?;
    let husks: Vec<Husk> = ctx.read()?;
    for ((look, husk), id) in looks.iter_mut().zip(husks).zip(ids) {
        let hurt = flashes(look, husk.health);
        let own = look.material.clone();
        let (material, swell) = match (hurt, husk.striking) {
            (true, _) => (HURT, 1.0),
            (false, true) => (STRIKING, 1.35),
            (false, false) => (own.as_str(), 1.0),
        };
        let place = standing(look.size * swell, Vec3::Z);
        show(ctx, id, look, material, &place)?;
    }
    ctx.write(&looks)
}

/// Shapes embers: small, and turning.
pub(crate) fn loot(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let mut looks: Vec<Look> = ctx.read()?;
    let turn = (ctx.tick() % 180) as f32 / 180.0 * std::f32::consts::TAU;
    for (look, id) in looks.iter_mut().zip(ids) {
        let own = look.material.clone();
        let mut place = standing(look.size, Vec3::new(sinf(turn), 0.0, cosf(turn)));
        place.translation.y += 0.25;
        show(ctx, id, look, &own, &place)?;
    }
    ctx.write(&looks)
}

/// Draws bolts from whoever fired to what they meet on this screen.
pub(crate) fn bolts(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let transforms: Vec<Transform> = ctx.read()?;
    for (who, bolt) in ctx.signals::<Bolt>()? {
        let Some(i) = ids.iter().position(|id| *id == who) else {
            continue;
        };
        let from = transforms[i].translation + BOLT_HEIGHT;
        let length = reach(ctx, from, bolt.aim)?;
        let beam = Transform {
            translation: from + bolt.aim * (length / 2.0),
            rotation: yaw(bolt.aim),
            scale: Vec3::new(0.1, 0.1, length),
        };
        ctx.spawn(vec![
            value(&MeshRenderer::new("builtin:mesh/cube", BOLT))?,
            value(&beam)?,
            value(&Fades { ticks: BOLT_TICKS })?,
        ]);
    }
    Ok(())
}

/// How far a bolt gets on this screen.
fn reach(ctx: &RunCtx<'_>, from: Vec3, aim: Vec3) -> Result<f32, String> {
    let filter = QueryFilter {
        layers: 0b101,
        ..QueryFilter::default()
    };
    let to = from + aim * BOLT_RANGE;
    let hit = ctx.sweep(QueryShape::Sphere(0.2), from, to, Quat::IDENTITY, &filter)?;
    Ok(hit.map_or(BOLT_RANGE, |h| h.distance.max(0.1)))
}

/// Takes away what has faded.
pub(crate) fn fades(ctx: &mut RunCtx<'_>) -> Result<(), String> {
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

/// Passes the connection's state on to the HUD.
pub(crate) fn link(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let connections: Vec<NetConnection> = ctx.read()?;
    for (id, now) in ids.into_iter().zip(connections) {
        ctx.signal(id, &Link { now })?;
    }
    Ok(())
}

/// Writes the lines on the screen.
pub(crate) fn hud(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    for (_, rejected) in ctx.signals::<ActionRejected>()? {
        ctx.log(&format!(
            "the server refused bolt {} ({})",
            rejected.key, rejected.action
        ));
    }
    let Some((_, link)) = ctx.signals::<Link>()?.into_iter().last() else {
        return Ok(());
    };
    let mine = ctx.signals::<Mine>()?.last().map(|(id, _)| *id);
    let mut seen = ctx.signals::<Seen>()?;
    seen.sort_by_key(|(_, s)| s.player);
    let me = seen.iter().find(|(id, _)| Some(*id) == mine);
    let lines: Vec<Hud> = ctx.read()?;
    let mut texts: Vec<UiText> = ctx.read()?;
    let mut changed = false;
    for (hud, text) in lines.iter().zip(&mut texts) {
        let says = match hud.line {
            HudLine::Connection => connection(&link.now),
            HudLine::Me => me.map(|(_, s)| own_line(&s.fighter)).unwrap_or_default(),
            HudLine::Team => team(&seen),
        };
        if let Some(run) = text.runs.first_mut().filter(|run| run.text != says) {
            run.text = says;
            changed = true;
        }
    }
    match changed {
        true => ctx.write(&texts),
        false => Ok(()),
    }
}

fn name(player: u16) -> &'static str {
    NAMES[usize::from(player) % NAMES.len()]
}

fn connection(now: &NetConnection) -> String {
    match (now.state, now.player) {
        (ConnectionState::Joined, Some(player)) => format!("Connected: you are {}", name(player)),
        (ConnectionState::Joined, None) => "Connected".into(),
        (ConnectionState::Connecting, _) => "Connecting...".into(),
        (ConnectionState::Refused, _) => "The server refused: it is full, or another build".into(),
        (ConnectionState::Lost, _) => "Connection lost".into(),
    }
}

fn own_line(me: &Fighter) -> String {
    match me.down {
        0 => format!(
            "Health {}   Score {}   Hits {} (late {})",
            me.health, me.score, me.hits, me.late
        ),
        ticks => format!("Down: up again in {} s", ticks.div_ceil(60)),
    }
}

fn team(seen: &[(EntityId, Seen)]) -> String {
    let each = seen.iter().map(|(_, s)| match s.fighter.down {
        0 => format!("{} {}", name(s.player), s.fighter.score),
        _ => format!("{} down", name(s.player)),
    });
    each.collect::<Vec<_>>().join("   ")
}
