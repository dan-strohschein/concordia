//! How fighters look: a tinted person who walks, leans into blows, flinches and falls, with a
//! post over the head that shrinks with their health.

use std::collections::BTreeMap;

use concordia_core::math::Vec3;
use concordia_script_guest::scene::{MeshRenderer, Parent, Transform};
use concordia_script_guest::{EntityId, RunCtx, SpawnOptions, SpawnTransform, value};
use serde_json::json;

use crate::blows::flat;
use crate::engine::AnimGraphPlayer;
use crate::{Fighter, Hurt, Look, Pace, Puppet, Stage, pitch};

/// The person, and the part of it that is animated.
const PERSON: &str = "prefabs/fighter.prefab.ron";
const PUPPET: &str = "Character/Mannequin";
const MODEL: &str = "asset:01a209fb-29ed-76d3-b691-6c465bcdeec7";
/// The colour of a health post, and its height when whole.
const POST: &str = "asset:01a30f05-b6e3-7fff-96e1-496aa791ba07";
const POST_HEIGHT: f32 = 0.7;
/// The speed of a full walk (m/s).
const FULL_WALK: f32 = 1.6;
/// A walk that changes less than this isn't sent.
const SAME_WALK: f32 = 0.05;

/// Gives newcomers a body, then moves it with its fighter.
pub(crate) fn show(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let mut looks: Vec<Look> = ctx.read()?;
    let fighters: Vec<Fighter> = ctx.read()?;
    let transforms: Vec<Transform> = ctx.read()?;
    let hurts = ctx.signals::<Hurt>()?;
    for (i, look) in looks.iter_mut().enumerate() {
        let (id, fighter, at) = (ids[i], &fighters[i], transforms[i].translation);
        if look.body.is_none() {
            look.last = at;
            dress(ctx, id, look)?;
        }
        lean(ctx, look, fighter)?;
        let walk = flat(at - look.last).length() / ctx.dt() / (FULL_WALK * look.size);
        let walk = walk.clamp(0.0, 1.0);
        look.last = at;
        let flinch = hurts.iter().any(|(who, _)| *who == id);
        if flinch || (walk - look.walk).abs() > SAME_WALK {
            look.walk = walk;
            ctx.signal(id, &Pace { walk, flinch })?;
        }
        if let Some(bar) = look
            .bar
            .filter(|_| fighter.fallen.is_some() && !fighter.friend)
        {
            ctx.despawn(bar);
            look.bar = None;
        }
        let share = fighter.health / fighter.most;
        if let Some(bar) = look.bar.filter(|_| (share - look.shown).abs() > 1e-3) {
            look.shown = share;
            ctx.insert(bar, &post(look.size, share))?;
        }
    }
    ctx.write(&looks)
}

/// A person in the fighter's colours, and the post over their head.
fn dress(ctx: &mut RunCtx<'_>, id: EntityId, look: &mut Look) -> Result<(), String> {
    let place = SpawnTransform {
        scale: Vec3::splat(look.size),
        ..SpawnTransform::at(Vec3::ZERO)
    };
    let cloth = MeshRenderer::new(format!("{MODEL}#mesh/Mannequin/0"), &look.material);
    let shirt = MeshRenderer::new(format!("{MODEL}#mesh/Mannequin/1"), &look.material);
    let options = SpawnOptions::default()
        .at(place)
        .under(id)
        .set(PUPPET, &Puppet { of: id })?
        .set(PUPPET, &cloth)?
        .set(&format!("{PUPPET}/Mannequin primitive 1"), &shirt)?;
    look.body = Some(ctx.spawn_prefab_actor(PERSON, options)?);
    look.shown = 1.0;
    look.bar = Some(ctx.spawn_actor(vec![
        value(&Parent(id))?,
        value(&MeshRenderer::new("builtin:mesh/cube", POST))?,
        value(&post(look.size, 1.0))?,
    ]));
    Ok(())
}

fn post(size: f32, share: f32) -> Transform {
    let high = (POST_HEIGHT * share).max(0.01);
    Transform {
        translation: Vec3::new(0.0, 2.0 * size + high / 2.0, 0.0),
        scale: Vec3::new(0.12, high, 0.12),
        ..Transform::default()
    }
}

/// Back while winding up, forward as the blow lands, flat once fallen.
fn lean(ctx: &mut RunCtx<'_>, look: &mut Look, fighter: &Fighter) -> Result<(), String> {
    let wanted = match (&fighter.fallen, fighter.blow.as_ref().map(|b| b.stage)) {
        (Some(_), _) => -1.5,
        (_, Some(Stage::WindUp)) => -0.35,
        (_, Some(Stage::Recover)) => 0.45,
        (_, Some(Stage::Reel)) => -0.6,
        _ => 0.0,
    };
    let left: f32 = wanted - look.lean;
    let Some(body) = look.body.filter(|_| left.abs() > 1e-3) else {
        return Ok(());
    };
    look.lean += left.clamp(-0.12, 0.12);
    ctx.patch(body, "Transform", &json!({ "rotation": pitch(look.lean) }))
}

/// Walks and flinches each puppet as its fighter does.
pub(crate) fn animate(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let puppets: Vec<Puppet> = ctx.read()?;
    let mut players: Vec<AnimGraphPlayer> = ctx.read()?;
    let paces: BTreeMap<EntityId, Pace> = ctx.signals::<Pace>()?.into_iter().collect();
    for (puppet, player) in puppets.iter().zip(&mut players) {
        let Some(pace) = paces.get(&puppet.of) else {
            continue;
        };
        player.floats.insert("walk_amount".into(), pace.walk);
        if pace.flinch {
            player.triggers.push("startle_now".into());
        }
    }
    ctx.write(&players)
}
