//! What only the server decides: who is in, hits, damage, husks and embers.

use concordia_core::math::{Quat, Vec3};
use concordia_script_guest::math::{cosf, sinf};
use concordia_script_guest::scene::Transform;
use concordia_script_guest::{EntityId, QueryFilter, QueryShape, RunCtx, TraceHit};
use serde_json::json;

use crate::engine::{CharacterMotion, NetOwner, NetPlayerJoined, NetPlayerLeft};
use crate::{
    Arena, BOLT_HEIGHT, BOLT_RANGE, Ember, FULL_HEALTH, Fighter, Grab, Hurt, Husk, Husks, Reward,
    Weapon, Where, level,
};

/// A player's metres a second.
const SPEED: f32 = 5.0;
/// Ticks a player lies down.
const DOWN_TICKS: u32 = 180;
/// A bolt's radius in metres.
const BOLT_RADIUS: f32 = 0.2;
/// The layers a bolt meets: the yard (0) and husks (2).
const BOLT_LAYERS: u16 = 0b101;
/// Husks: metres a second, how near they strike from and reach to, and what a strike costs.
const HUSK_SPEED: f32 = 2.8;
const STRIKE_FROM: f32 = 1.3;
const STRIKE_REACH: f32 = 1.8;
const STRIKE: i32 = 7;
/// Ticks a husk shows that it will strike, and rests after.
const WINDUP: u32 = 30;
const REST: u32 = 50;
/// Ticks between husks coming in, and the most there are.
const HUSK_EVERY: u32 = 75;
const MOST_HUSKS: u32 = 12;
/// How near an ember must be to pick it up, what it gives and how long it lies there.
const REACH: f32 = 1.8;
const EMBER: Reward = Reward {
    score: 5,
    health: 15,
};
const EMBER_TICKS: u32 = 60 * 30;
/// Points for a husk.
const HUSK_SCORE: u32 = 1;

/// Where player `player` starts.
fn start(player: u16) -> Vec3 {
    let side = |bit: u16| if player & bit == 0 { -2.0 } else { 2.0 };
    Vec3::new(side(1), 0.0, side(2))
}

/// Lets joining players in, and brings husks in while anyone plays.
pub(crate) fn host(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    for (_, joined) in ctx.signals::<NetPlayerJoined>()? {
        let fighter = ctx.spawn_template_actor("fighter");
        ctx.insert(
            fighter,
            &NetOwner {
                player: joined.player,
            },
        )?;
        place(ctx, fighter, start(joined.player))?;
        ctx.log(&format!("player {} is in", joined.player + 1));
    }
    let players = ctx.signals::<Where>()?.len() as u32;
    let husks = ctx.signals::<Husks>()?.last().map_or(0, |(_, h)| h.count);
    let wanted = match players {
        0 => 0,
        n => (1 + 2 * n).min(MOST_HUSKS),
    };
    let mut arenas: Vec<Arena> = ctx.read()?;
    for arena in &mut arenas {
        arena.wait = arena.wait.saturating_sub(1);
        if husks < wanted && arena.wait == 0 {
            arena.wait = HUSK_EVERY;
            arena.husks = arena.husks.wrapping_add(1);
            let husk = ctx.spawn_template_actor("husk");
            place(ctx, husk, gate(arena.husks))?;
        }
    }
    ctx.write(&arenas)
}

/// Where the `n`th husk comes in: all round the edge, never twice running on one side.
fn gate(n: u32) -> Vec3 {
    let turn = (n % 360) as f32 * 2.4;
    Vec3::new(sinf(turn), 0.0, cosf(turn)) * 12.5
}

fn place(ctx: &mut RunCtx<'_>, entity: EntityId, at: Vec3) -> Result<(), String> {
    ctx.patch(entity, "Transform", &json!({ "translation": at }))
}

/// Takes out the characters of players who left.
pub(crate) fn leave(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let gone = ctx.signals::<NetPlayerLeft>()?;
    let owners: Vec<NetOwner> = ctx.read()?;
    for (id, owner) in ctx.ids().to_vec().into_iter().zip(owners) {
        if gone.iter().any(|(_, g)| g.player == owner.player) {
            ctx.despawn_tree(id);
            ctx.log(&format!("player {} is out", owner.player + 1));
        }
    }
    Ok(())
}

/// Checks this tick's bolts against husks where the player who fired saw them.
pub(crate) fn hits(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let weapons: Vec<Weapon> = ctx.read()?;
    let transforms: Vec<Transform> = ctx.read()?;
    let owners: Vec<NetOwner> = ctx.read()?;
    let mut fighters: Vec<Fighter> = ctx.read()?;
    let husks = ctx.lookup::<Husk>()?;
    for (i, weapon) in weapons.iter().enumerate() {
        let Some(aim) = weapon.fired else {
            continue;
        };
        let from = transforms[i].translation + BOLT_HEIGHT;
        let hit = match bolt(ctx, from, aim, Some(owners[i].player)) {
            Ok(hit) => hit,
            // Too long ago to look back (`rewind_cap_ms`): the husks where they are now.
            Err(_) => {
                fighters[i].late += 1;
                bolt(ctx, from, aim, None)?
            }
        };
        let Some(hit) = hit else {
            continue;
        };
        if husks.get(hit.entity)?.is_some() {
            fighters[i].hits += 1;
            let by = Some(ids[i]);
            ctx.signal(hit.entity, &Hurt { amount: 1, by })?;
        }
    }
    ctx.write(&fighters)
}

/// The first thing a bolt meets, as player `seen_by` saw the world (none: as it is).
fn bolt(
    ctx: &RunCtx<'_>,
    from: Vec3,
    aim: Vec3,
    seen_by: Option<u16>,
) -> Result<Option<TraceHit>, String> {
    let filter = QueryFilter {
        layers: BOLT_LAYERS,
        seen_by,
        ..QueryFilter::default()
    };
    let shape = QueryShape::Sphere(BOLT_RADIUS);
    ctx.sweep(
        shape,
        from,
        from + aim * BOLT_RANGE,
        Quat::IDENTITY,
        &filter,
    )
}

/// Hurts, rewards, puts down and raises players, and says where they are.
pub(crate) fn fighters(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let mut fighters: Vec<Fighter> = ctx.read()?;
    let transforms: Vec<Transform> = ctx.read()?;
    let owners: Vec<NetOwner> = ctx.read()?;
    let hurts = ctx.signals::<Hurt>()?;
    let rewards = ctx.signals::<Reward>()?;
    for (i, fighter) in fighters.iter_mut().enumerate() {
        let id = ids[i];
        for (_, reward) in rewards.iter().filter(|(on, _)| *on == id) {
            fighter.score += reward.score;
            if fighter.down == 0 {
                fighter.health = (fighter.health + reward.health).min(FULL_HEALTH);
            }
        }
        if fighter.down > 0 {
            fighter.down -= 1;
            if fighter.down == 0 {
                fighter.health = FULL_HEALTH;
                place(ctx, id, start(owners[i].player))?;
                walk_at(ctx, id, SPEED)?;
            }
        } else {
            let hurt: i32 = hurts
                .iter()
                .filter(|(on, _)| *on == id)
                .map(|(_, h)| h.amount)
                .sum();
            fighter.health = (fighter.health - hurt).max(0);
            if fighter.health == 0 {
                fighter.down = DOWN_TICKS;
                walk_at(ctx, id, 0.0)?;
            }
        }
        let now = Where {
            at: transforms[i].translation,
            up: fighter.down == 0,
        };
        ctx.signal(id, &now)?;
    }
    ctx.write(&fighters)
}

fn walk_at(ctx: &mut RunCtx<'_>, id: EntityId, speed: f32) -> Result<(), String> {
    ctx.patch(id, "CharacterMover", &json!({ "max_speed": speed }))
}

/// Husks go for the nearest player, stop, show that they will strike, and strike. One that takes
/// its last hit leaves an ember.
pub(crate) fn husks(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let mut husks: Vec<Husk> = ctx.read()?;
    let mut motions: Vec<CharacterMotion> = ctx.read()?;
    let transforms: Vec<Transform> = ctx.read()?;
    let hurts = ctx.signals::<Hurt>()?;
    let players = ctx.signals::<Where>()?;
    for (i, husk) in husks.iter_mut().enumerate() {
        let (id, at) = (ids[i], transforms[i].translation);
        let mut last = None;
        for (_, hurt) in hurts.iter().filter(|(on, _)| *on == id) {
            husk.health -= hurt.amount;
            last = hurt.by.or(last);
        }
        if husk.health <= 0 {
            fall(ctx, id, at, last)?;
            continue;
        }
        let nearest = nearest(&players, at);
        motions[i].velocity = Vec3::ZERO;
        husk.wait = husk.wait.saturating_sub(1);
        if husk.striking && husk.wait == 0 {
            strike(ctx, id, nearest)?;
            husk.striking = false;
            husk.wait = REST;
        } else if let Some((_, to)) = nearest.filter(|_| !husk.striking) {
            if to.length() > STRIKE_FROM {
                motions[i].velocity = level(to).unwrap_or_default() * HUSK_SPEED;
            } else if husk.wait == 0 {
                husk.striking = true;
                husk.wait = WINDUP;
            }
        }
    }
    if let Some(first) = ids.first() {
        let count = ids.len() as u32;
        ctx.signal(*first, &Husks { count })?;
    }
    ctx.write(&husks)?;
    ctx.write(&motions)
}

/// The nearest standing player, and the way there.
fn nearest(players: &[(EntityId, Where)], at: Vec3) -> Option<(EntityId, Vec3)> {
    let standing = players.iter().filter(|(_, p)| p.up);
    standing
        .map(|(id, p)| (*id, p.at - at))
        .min_by(|(_, a), (_, b)| a.length().total_cmp(&b.length()))
}

fn strike(
    ctx: &mut RunCtx<'_>,
    husk: EntityId,
    nearest: Option<(EntityId, Vec3)>,
) -> Result<(), String> {
    match nearest.filter(|(_, to)| to.length() <= STRIKE_REACH) {
        Some((player, _)) => {
            let by = Some(husk);
            ctx.signal(player, &Hurt { amount: STRIKE, by })
        }
        None => Ok(()),
    }
}

fn fall(
    ctx: &mut RunCtx<'_>,
    husk: EntityId,
    at: Vec3,
    by: Option<EntityId>,
) -> Result<(), String> {
    ctx.despawn_tree(husk);
    let ember = ctx.spawn_template_actor("ember");
    place(ctx, ember, at)?;
    let reward = Reward {
        score: HUSK_SCORE,
        health: 0,
    };
    by.map_or(Ok(()), |player| ctx.signal(player, &reward))
}

/// Gives embers to standing players who ask within reach: one ember an ask, one player an ember.
pub(crate) fn embers(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let transforms: Vec<Transform> = ctx.read()?;
    let mut embers: Vec<Ember> = ctx.read()?;
    let players = ctx.signals::<Where>()?;
    let mut taken = vec![false; ids.len()];
    for (player, _) in ctx.signals::<Grab>()? {
        let Some((_, place)) = players.iter().find(|(id, p)| *id == player && p.up) else {
            continue;
        };
        let away = |i: &usize| (transforms[*i].translation - place.at).length();
        let free = (0..ids.len()).filter(|i| !taken[*i] && away(i) <= REACH);
        if let Some(i) = free.min_by(|a, b| away(a).total_cmp(&away(b))) {
            taken[i] = true;
            ctx.signal(player, &EMBER)?;
        }
    }
    for (i, ember) in embers.iter_mut().enumerate() {
        ember.age += 1;
        if taken[i] || ember.age > EMBER_TICKS {
            ctx.despawn_tree(ids[i]);
        }
    }
    ctx.write(&embers)
}
