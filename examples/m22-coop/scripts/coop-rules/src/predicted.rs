//! Firing. The player's own client runs this at once and again after a correction; the server's run
//! is the one that counts. It reads and writes only its declared components.

use concordia_script_guest::{EntityId, MoveInput, PredictedActions, RunCtx, StartAction};

use crate::{Bolt, FIRE, Fighter, Weapon, level};

/// Seconds between bolts.
const RELOAD: f32 = 0.3;
/// Seconds a bolt may come early: the server may have been without a tick or two of input. What it
/// is early by is added to the next wait, so nobody fires faster than the reload.
const EARLY: f32 = 0.05;

/// Turns players the way they walk, and starts the bolts they ask for.
pub(crate) fn fire(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let mut weapons: Vec<Weapon> = ctx.read()?;
    let mut actions: Vec<PredictedActions> = ctx.read()?;
    let fighters: Vec<Fighter> = ctx.read()?;
    let moves = ctx.signals::<MoveInput>()?;
    let asked = ctx.signals::<StartAction>()?;
    for (i, weapon) in weapons.iter_mut().enumerate() {
        weapon.cooldown = (weapon.cooldown - ctx.dt()).max(-EARLY);
        weapon.fired = None;
        if fighters[i].down > 0 {
            continue;
        }
        if let Some(way) = of(&moves, ids[i]).find_map(|m| level(m.direction))
            && weapon.cooldown <= 0.0
        {
            weapon.facing = way;
        }
        for ask in of(&asked, ids[i]).filter(|a| a.action == FIRE) {
            let Some(aim) = level(ask.aim) else {
                continue;
            };
            if weapon.cooldown > EARLY || !actions[i].start(ask.key) {
                continue;
            }
            weapon.cooldown += RELOAD;
            weapon.facing = aim;
            weapon.fired = Some(aim);
            let key = ask.key;
            ctx.signal(ids[i], &Bolt { key, aim })?;
        }
    }
    ctx.write(&weapons)?;
    ctx.write(&actions)
}

/// The signals raised on `id`.
fn of<T>(signals: &[(EntityId, T)], id: EntityId) -> impl Iterator<Item = &T> {
    signals
        .iter()
        .filter(move |(on, _)| *on == id)
        .map(|(_, s)| s)
}
