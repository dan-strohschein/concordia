//! The scenarios: who is in each, and the normal and hard settings.

use concordia_core::math::Vec3;
use concordia_script_guest::math::atan2f;
use concordia_script_guest::{EntityId, RunCtx, Target};
use serde_json::json;

use crate::blows::heading;
use crate::{Begin, Walker, yaw};

/// Where the player starts.
pub(crate) const START: Vec3 = Vec3::new(0.0, 0.0, 12.0);
/// The player's health.
const HEALTH: f32 = 100.0;
/// The player's health among fifty, so the crowd has someone to fight.
const HEALTH_IN_CROWD: f32 = 100_000.0;

/// A scenario: its key's action, and who is where (x and z).
type Scenario = (&'static str, &'static [(&'static str, f32, f32)]);

/// Every scenario but the crowd.
const SCENARIOS: [Scenario; 7] = [
    (
        "swarmers",
        &[
            ("swarmer", -2.5, 2.0),
            ("swarmer", 0.0, -1.0),
            ("swarmer", 5.0, 2.0),
            ("swarmer", -3.0, -3.0),
            ("swarmer", 3.0, -3.0),
            ("swarmer", 0.0, -5.0),
        ],
    ),
    ("brute", &[("brute", 0.0, 2.0)]),
    ("archers", &[("archer", -5.0, 0.0), ("archer", 5.0, 0.0)]),
    (
        "caller",
        &[
            ("caller", 0.0, -1.0),
            ("swarmer", -18.0, -19.0),
            ("swarmer", 18.0, -19.0),
        ],
    ),
    (
        "guard",
        &[
            ("guard", 2.0, 14.0),
            ("swarmer", -2.5, 2.0),
            ("swarmer", 0.0, -1.0),
            ("swarmer", 5.0, 2.0),
            ("brute", 0.0, -4.0),
        ],
    ),
    (
        "mixed",
        &[
            ("guard", 2.0, 14.0),
            ("swarmer", -2.5, 2.0),
            ("swarmer", 5.0, 2.0),
            ("swarmer", -1.0, -3.0),
            ("swarmer", 7.0, -2.0),
            ("brute", 0.0, 0.0),
            ("archer", -4.0, -4.0),
            ("caller", 4.0, -6.0),
        ],
    ),
    ("boss", &[("boss", 0.0, 0.0)]),
];

/// Who makes up the crowd of fifty.
const CROWD: [(&str, u32); 4] = [("swarmer", 30), ("brute", 8), ("archer", 8), ("caller", 4)];

/// Every scenario's action, for the keys.
pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    SCENARIOS.iter().map(|(name, _)| *name).chain(["fifty"])
}

/// Starts `walker.scenario` afresh; earlier fighters leave.
pub(crate) fn begin(
    ctx: &mut RunCtx<'_>,
    player: EntityId,
    walker: &mut Walker,
) -> Result<(), String> {
    walker.round += 1;
    set_level(ctx, player, walker.hard)?;
    let crowd = walker.scenario == "fifty";
    let begin = Begin {
        round: walker.round,
        health: if crowd { HEALTH_IN_CROWD } else { HEALTH },
    };
    ctx.signal(player, &begin)?;
    if crowd {
        return bring_crowd(ctx, walker.round);
    }
    let found = SCENARIOS.iter().find(|(name, _)| *name == walker.scenario);
    for (kind, x, z) in found.map_or(&[][..], |(_, who)| who) {
        bring(ctx, kind, Vec3::new(*x, 0.0, *z), START, walker.round)?;
    }
    Ok(())
}

/// Hard: every profile's `hard` variant, and more may strike at once.
fn set_level(ctx: &mut RunCtx<'_>, player: EntityId, hard: bool) -> Result<(), String> {
    let variants: &[&str] = if hard { &["hard"] } else { &[] };
    ctx.patch(player, "ai.Variants", &json!({ "variants": variants }))?;
    let (strike, shoot) = if hard { (4, 2) } else { (2, 1) };
    let pools = json!({ "pools": { "strike": { "limit": strike }, "shoot": { "limit": shoot } } });
    ctx.patch(player, "ai.TurnPools", &pools)
}

fn bring_crowd(ctx: &mut RunCtx<'_>, round: u32) -> Result<(), String> {
    for (kind, count) in CROWD {
        for _ in 0..count {
            let (turn, out) = (ctx.rng().next_f32(), ctx.rng().next_f32());
            let way = crate::toward(turn * std::f32::consts::TAU);
            let at =
                (START + way * (8.0 + out * 12.0)).clamp(Vec3::splat(-22.0), Vec3::splat(22.0));
            bring(ctx, kind, at, START, round)?;
        }
    }
    Ok(())
}

/// Brings a `kind` in at `at`, facing `face`.
pub(crate) fn bring(
    ctx: &mut RunCtx<'_>,
    kind: &str,
    at: Vec3,
    face: Vec3,
    round: u32,
) -> Result<Target, String> {
    let at = ctx.project_point_to_navigation(at)?.unwrap_or(at);
    let to = heading(at, face);
    let actor = ctx.spawn_template(kind);
    let place = json!({ "translation": at, "rotation": yaw(atan2f(to.x, to.z)) });
    ctx.patch(actor, "Transform", &place)?;
    ctx.patch(actor, "arena.Fighter", &json!({ "round": round }))?;
    Ok(actor)
}
