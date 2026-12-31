//! The fight: blows wind up, land and recover; arrows fly; fighters are hurt, interrupted and
//! fall; the boss passes its health marks. Every fighter is in one batch, the player too.

use concordia_core::math::Vec3;
use concordia_script_guest::math::atan2f;
use concordia_script_guest::scene::{MeshRenderer, Transform};
use concordia_script_guest::{EntityId, QueryFilter, RunCtx, value};
use serde_json::json;

use crate::blows::{Reach, Rule, flat, heading, in_circle, in_front, passes, rule_of};
use crate::engine::{ActAborted, ActDone, ActStarted, BbValue, Damaged, Tell};
use crate::{
    Arrow, Begin, Blow, Fell, Fighter, Hurt, Interrupted, Landed, PhaseBegan, Stage, Swing, Tally,
    Where, scenarios, toward, yaw,
};

/// Ticks an interrupted fighter reels.
const REEL: u32 = 50;
/// Ticks a fallen foe lies there.
const LIES: u32 = 50;
/// The share of health left at each of the boss's marks, and the variants from there on.
const MARKS: [(f32, &[&str]); 2] = [(0.66, &["calls"]), (0.33, &["calls", "furious"])];
/// How near a foe the player's blow turns to by itself, in metres.
const HELP: f32 = 3.5;
/// Nobody is summoned past this many foes.
const FULL: usize = 24;
/// How wide a fighter is to an arrow, how high it flies, and how long, in ticks.
const WIDTH: f32 = 0.55;
const ARROW_HEIGHT: f32 = 1.1;
const ARROW_TICKS: u32 = 90;
/// The colour of an arrow.
const ARROW: &str = "asset:01a30f05-b6e3-7fff-96e1-496aa791ba07";

/// A blow that reached someone.
struct Hit {
    on: usize,
    by: usize,
    damage: f32,
    interrupts: bool,
}

/// Who is where, and on whose side.
struct Field {
    ids: Vec<EntityId>,
    at: Vec<Vec3>,
    friend: Vec<bool>,
    stands: Vec<bool>,
}

impl Field {
    /// Those `i` may hurt.
    fn foes(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let side = self.friend[i];
        (0..self.ids.len()).filter(move |j| self.stands[*j] && self.friend[*j] != side)
    }

    fn place(&self, id: EntityId) -> Option<Vec3> {
        let i = self.ids.iter().position(|other| *other == id)?;
        Some(self.at[i])
    }
}

/// One tick of the fight.
pub(crate) fn fight(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let mut fighters: Vec<Fighter> = ctx.read()?;
    let transforms: Vec<Transform> = ctx.read()?;
    let player = ctx.signals::<Where>()?.into_iter().last();
    let hero = player.as_ref().map(|(id, _)| *id);
    if let Some((_, begin)) = ctx.signals::<Begin>()?.into_iter().last() {
        turn_over(ctx, &ids, &mut fighters, hero, begin)?;
    }
    let field = Field {
        at: transforms.iter().map(|t| t.translation).collect(),
        friend: fighters.iter().map(|f| f.friend).collect(),
        stands: fighters.iter().map(|f| f.fallen.is_none()).collect(),
        ids,
    };
    start(ctx, &field, &mut fighters)?;
    let mut hits = Vec::new();
    for (i, fighter) in fighters.iter_mut().enumerate() {
        fly(ctx, &field, i, fighter, &mut hits)?;
        if field.stands[i] {
            advance(ctx, &field, i, fighter, &mut hits)?;
        }
    }
    let dodging = player.is_some_and(|(_, p)| p.dodging);
    hits.retain(|h| !(dodging && Some(field.ids[h.on]) == hero));
    for hit in hits {
        hurt(ctx, &field, &mut fighters, &hit)?;
    }
    for (i, fighter) in fighters.iter_mut().enumerate() {
        lie(ctx, field.ids[i], fighter, Some(field.ids[i]) == hero);
    }
    if let Some(hero) = hero {
        tally(ctx, hero, &field, &fighters)?;
    }
    ctx.write(&fighters)
}

/// A scenario starts: earlier fighters leave, and the player is whole again.
fn turn_over(
    ctx: &mut RunCtx<'_>,
    ids: &[EntityId],
    fighters: &mut [Fighter],
    hero: Option<EntityId>,
    begin: Begin,
) -> Result<(), String> {
    for (id, fighter) in ids.iter().zip(fighters) {
        let is_hero = Some(*id) == hero;
        if !is_hero && fighter.round >= begin.round {
            continue;
        }
        drop_blow(ctx, fighter);
        for arrow in fighter.arrows.drain(..) {
            ctx.despawn(arrow.body);
        }
        if is_hero {
            *fighter = Fighter {
                health: begin.health,
                most: begin.health,
                friend: true,
                round: begin.round,
                ..Fighter::default()
            };
            ctx.patch(*id, "ai.Faction", &json!({ "name": "player" }))?;
        } else {
            fighter.fallen = Some(LIES);
        }
    }
    Ok(())
}

/// Begins what actors and the player asked for, and drops what actors dropped.
fn start(ctx: &mut RunCtx<'_>, field: &Field, fighters: &mut [Fighter]) -> Result<(), String> {
    let started = ctx.signals::<ActStarted>()?;
    let aborted = ctx.signals::<ActAborted>()?;
    let swings = ctx.signals::<Swing>()?;
    for (i, fighter) in fighters
        .iter_mut()
        .enumerate()
        .filter(|(i, _)| field.stands[*i])
    {
        let (id, at) = (field.ids[i], field.at[i]);
        let mine = |act: u64| fighter.blow.as_ref().is_some_and(|b| b.act == Some(act));
        if aborted.iter().any(|(who, a)| *who == id && mine(a.act)) {
            drop_blow(ctx, fighter);
        }
        for (_, s) in started.iter().filter(|(who, _)| *who == id) {
            let Some(rule) = rule_of(&s.action) else {
                ctx.log(&format!("the arena has no rule for {:?}", s.action));
                ctx.signal(
                    id,
                    &ActDone {
                        act: s.act,
                        success: false,
                    },
                )?;
                continue;
            };
            let target = s.target.and_then(|t| field.place(t));
            let aim = target.map_or(Vec3::new(0.0, 0.0, 1.0), |t| heading(at, t));
            wind_up(ctx, fighter, at, (&s.action, Some(s.act)), aim, rule)?;
        }
        for (_, s) in swings.iter().filter(|(who, _)| *who == id) {
            if let (Some(rule), None) = (rule_of(&s.action), &fighter.blow) {
                let aim = near(field, i).map_or(toward(s.yaw), |foe| heading(at, foe));
                wind_up(ctx, fighter, at, (&s.action, None), aim, rule)?;
            }
        }
    }
    Ok(())
}

/// The nearest foe the player's blow turns to.
fn near(field: &Field, i: usize) -> Option<Vec3> {
    let away = |p: &Vec3| flat(*p - field.at[i]).length();
    let foes = field.foes(i).map(|j| field.at[j]);
    foes.filter(|p| away(p) <= HELP)
        .min_by(|a, b| away(a).total_cmp(&away(b)))
}

fn wind_up(
    ctx: &mut RunCtx<'_>,
    fighter: &mut Fighter,
    at: Vec3,
    (action, act): (&str, Option<u64>),
    aim: Vec3,
    rule: Rule,
) -> Result<(), String> {
    drop_blow(ctx, fighter);
    let warning = match rule.reach {
        Reach::Ground { ahead, radius } => Some(warn(ctx, at + aim * ahead, radius)?),
        _ => None,
    };
    fighter.blow = Some(Blow {
        action: action.to_owned(),
        act,
        stage: Stage::WindUp,
        left: rule.wind_up,
        aim,
        warning,
    });
    Ok(())
}

/// A circle on the ground: a blow lands there soon.
fn warn(ctx: &mut RunCtx<'_>, middle: Vec3, radius: f32) -> Result<EntityId, String> {
    let id = ctx.spawn_template_actor("warning");
    let wide = Vec3::new(radius * 2.0, 0.04, radius * 2.0);
    ctx.patch(
        id,
        "Transform",
        &json!({ "translation": middle, "scale": wide }),
    )?;
    let shape = json!({ "shape": { "Circle": { "radius": radius } } });
    ctx.patch(id, "ai.Danger", &shape)?;
    Ok(id)
}

fn drop_blow(ctx: &mut RunCtx<'_>, fighter: &mut Fighter) {
    if let Some(warning) = fighter.blow.take().and_then(|b| b.warning) {
        ctx.despawn(warning);
    }
}

/// Moves `i`'s blow on by a tick; one that lands adds its hits.
fn advance(
    ctx: &mut RunCtx<'_>,
    field: &Field,
    i: usize,
    fighter: &mut Fighter,
    hits: &mut Vec<Hit>,
) -> Result<(), String> {
    let Some(blow) = &mut fighter.blow else {
        return Ok(());
    };
    blow.left = blow.left.saturating_sub(1);
    let Some(rule) = rule_of(&blow.action).filter(|_| blow.left == 0) else {
        return Ok(());
    };
    let id = field.ids[i];
    if blow.stage != Stage::WindUp {
        if let Some(act) = blow.act {
            let success = blow.stage == Stage::Recover;
            ctx.signal(id, &ActDone { act, success })?;
        }
        fighter.blow = None;
        return Ok(());
    }
    blow.stage = Stage::Recover;
    blow.left = rule.recover;
    if let Some(warning) = blow.warning.take() {
        ctx.despawn(warning);
    }
    ctx.signal(
        id,
        &Landed {
            action: blow.action.clone(),
        },
    )?;
    let (at, aim) = (field.at[i], blow.aim);
    let mut reach = |within: &dyn Fn(Vec3) -> bool| {
        hits.extend(
            field
                .foes(i)
                .filter(|j| within(field.at[*j]))
                .map(|on| Hit {
                    on,
                    by: i,
                    damage: rule.damage,
                    interrupts: rule.interrupts,
                }),
        );
    };
    match rule.reach {
        Reach::Front(far) => reach(&|p| in_front(at, aim, p, far)),
        Reach::Ground { ahead, radius } => reach(&|p| in_circle(at + aim * ahead, radius, p)),
        Reach::Arrow(speed) => fighter
            .arrows
            .push(loose(ctx, at, aim * speed, rule.damage)?),
        Reach::Summon(count) => summon(ctx, field, i, (count, fighter.round))?,
    }
    Ok(())
}

fn loose(ctx: &mut RunCtx<'_>, at: Vec3, velocity: Vec3, damage: f32) -> Result<Arrow, String> {
    let at = at + Vec3::new(0.0, ARROW_HEIGHT, 0.0);
    let shown = Transform {
        translation: at,
        rotation: yaw(atan2f(velocity.x, velocity.z)),
        scale: Vec3::new(0.08, 0.08, 0.7),
    };
    let body = ctx.spawn_actor(vec![
        value(&MeshRenderer::new("builtin:mesh/cube", ARROW))?,
        value(&shown)?,
    ]);
    Ok(Arrow {
        body,
        at,
        velocity,
        left: ARROW_TICKS,
        damage,
    })
}

/// Swarmers appear around the fighter who called.
fn summon(
    ctx: &mut RunCtx<'_>,
    field: &Field,
    i: usize,
    (count, round): (u32, u32),
) -> Result<(), String> {
    let mates = (0..field.ids.len()).filter(|j| field.stands[*j] && !field.friend[*j]);
    let room = FULL.saturating_sub(mates.count()) as u32;
    let foe = field.foes(i).next().map_or(Vec3::ZERO, |j| field.at[j]);
    for k in 0..count.min(room) {
        let turn = std::f32::consts::TAU * k as f32 / count as f32;
        scenarios::bring(ctx, "swarmer", field.at[i] + toward(turn) * 2.5, foe, round)?;
    }
    Ok(())
}

/// Moves `i`'s arrows on: each ends at a foe, at a wall or after a while.
fn fly(
    ctx: &mut RunCtx<'_>,
    field: &Field,
    i: usize,
    fighter: &mut Fighter,
    hits: &mut Vec<Hit>,
) -> Result<(), String> {
    let solid = QueryFilter {
        characters: false,
        ..QueryFilter::default()
    };
    let mut flying = Vec::new();
    for mut arrow in std::mem::take(&mut fighter.arrows) {
        let to = arrow.at + arrow.velocity * ctx.dt();
        let on = field
            .foes(i)
            .find(|j| passes(arrow.at, to, field.at[*j]) < WIDTH);
        arrow.left = arrow.left.saturating_sub(1);
        if let Some(on) = on {
            hits.push(Hit {
                on,
                by: i,
                damage: arrow.damage,
                interrupts: false,
            });
        }
        if on.is_some() || arrow.left == 0 || ctx.line_trace(arrow.at, to, &solid)?.is_some() {
            ctx.despawn(arrow.body);
            continue;
        }
        arrow.at = to;
        ctx.patch(arrow.body, "Transform", &json!({ "translation": to }))?;
        flying.push(arrow);
    }
    fighter.arrows = flying;
    Ok(())
}

/// Takes health, stops a wind-up, passes the boss's marks, or fells.
fn hurt(
    ctx: &mut RunCtx<'_>,
    field: &Field,
    fighters: &mut [Fighter],
    hit: &Hit,
) -> Result<(), String> {
    let (id, by) = (field.ids[hit.on], field.ids[hit.by]);
    let fighter = &mut fighters[hit.on];
    if fighter.fallen.is_some() {
        return Ok(());
    }
    fighter.health = (fighter.health - hit.damage).max(0.0);
    ctx.signal(
        id,
        &Hurt {
            by,
            damage: hit.damage,
        },
    )?;
    ctx.signal(
        id,
        &Damaged {
            source: by,
            amount: hit.damage,
        },
    )?;
    if fighter.health <= 0.0 {
        return fall(ctx, id, fighter);
    }
    if hit.interrupts {
        interrupt(ctx, id, fighter)?;
    }
    if fighter.boss {
        pass_marks(ctx, id, fighter)?;
    }
    Ok(())
}

fn interrupt(ctx: &mut RunCtx<'_>, id: EntityId, fighter: &mut Fighter) -> Result<(), String> {
    let Some(blow) = fighter.blow.as_mut().filter(|b| b.stage == Stage::WindUp) else {
        return Ok(());
    };
    blow.stage = Stage::Reel;
    blow.left = REEL;
    if let Some(warning) = blow.warning.take() {
        ctx.despawn(warning);
    }
    ctx.signal(
        id,
        &Interrupted {
            action: blow.action.clone(),
        },
    )
}

/// Tells the boss its health, and gives it the variants of each mark it passes.
fn pass_marks(ctx: &mut RunCtx<'_>, id: EntityId, fighter: &mut Fighter) -> Result<(), String> {
    let share = fighter.health / fighter.most;
    let told = Tell {
        key: "health".into(),
        value: BbValue::Float(share),
    };
    ctx.signal(id, &told)?;
    while let Some((_, variants)) = MARKS.get(fighter.phase as usize).filter(|m| share <= m.0) {
        fighter.phase += 1;
        ctx.patch(id, "ai.Agent", &json!({ "variants": variants }))?;
        ctx.signal(
            id,
            &PhaseBegan {
                phase: fighter.phase,
            },
        )?;
    }
    Ok(())
}

/// Its mind goes off, so its turns go back; nobody notices the fallen.
fn fall(ctx: &mut RunCtx<'_>, id: EntityId, fighter: &mut Fighter) -> Result<(), String> {
    drop_blow(ctx, fighter);
    fighter.fallen = Some(0);
    ctx.signal(id, &Fell)?;
    if fighter.friend {
        ctx.patch(id, "ai.Faction", &json!({ "name": "fallen" }))?;
    }
    ctx.patch(id, "ai.Agent", &json!({ "enabled": false }))
}

/// The fallen lie a while, then go. The player stays.
fn lie(ctx: &mut RunCtx<'_>, id: EntityId, fighter: &mut Fighter, is_hero: bool) {
    let Some(ticks) = &mut fighter.fallen else {
        return;
    };
    *ticks += 1;
    if *ticks > LIES && !is_hero {
        for arrow in fighter.arrows.drain(..) {
            ctx.despawn(arrow.body);
        }
        ctx.despawn_tree(id);
    }
}

fn tally(
    ctx: &mut RunCtx<'_>,
    hero: EntityId,
    field: &Field,
    fighters: &[Fighter],
) -> Result<(), String> {
    let me = field.ids.iter().position(|id| *id == hero);
    let standing = |f: &&Fighter| !f.friend && f.fallen.is_none();
    let boss = fighters.iter().filter(standing).find(|f| f.boss);
    let tally = Tally {
        health: me.map_or(0.0, |i| fighters[i].health),
        foes: fighters.iter().filter(standing).count() as u32,
        boss: boss.map_or(0.0, |b| b.health / b.most),
    };
    ctx.signal(hero, &tally)
}
