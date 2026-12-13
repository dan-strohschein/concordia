//! The session's wall-clock start for scripts' dates (M21 21.37): read from the system clock once,
//! on the session's first tick, and logged as an external input; a replay reads the log instead,
//! so dates are the same on every run of a recording. Level travel carries it.

use concordia_core::external::ExternalInputs;
use concordia_script::protocol::date::{WALL_CLOCK_SOURCE, WallClock};
use concordia_terra::{FnSystem, Phase, Schedule, SystemCtx, World, system};

/// The system that seeds [`WallClock`].
pub const WALL_CLOCK_SYSTEM: &str = "scripts.wall_clock";

/// Adds the seeding system to `schedule` (first in `PrePhysics`, before any script processor).
pub(crate) fn schedule(schedule: &mut Schedule) {
    schedule.add_in(Phase::PrePhysics, seeder());
}

fn seeder() -> FnSystem<impl FnMut(&mut World, &SystemCtx<'_>) + Send> {
    system(
        WALL_CLOCK_SYSTEM,
        |world: &mut World, ctx: &SystemCtx<'_>| {
            seed(world, ctx.tick.0, system_now_ms);
        },
    )
}

/// Seeds `world`'s [`WallClock`] on `tick` unless it has one: from the recording in a replay,
/// otherwise from `now`, logged.
pub fn seed(world: &mut World, tick: u64, now: impl FnOnce() -> i64) {
    if world.resource::<WallClock>().is_some() {
        return;
    }
    if world.resource::<ExternalInputs>().is_none() {
        world.insert_resource(ExternalInputs::default());
    }
    let Some(log) = world.resource_mut::<ExternalInputs>() else {
        return;
    };
    let clock = match log.is_playback() {
        true => match log
            .recorded(tick, WALL_CLOCK_SOURCE)
            .map(WallClock::from_payload)
        {
            Some(Ok(clock)) => clock,
            Some(Err(e)) => {
                tracing::warn!(target: "concordia::script", error = %e, "recorded wall clock unreadable; dates start at 0");
                WallClock::default()
            }
            None => WallClock::default(),
        },
        false => {
            let clock = WallClock {
                origin_unix_ms: now(),
            };
            log.apply(tick, WALL_CLOCK_SOURCE, &clock.payload());
            clock
        }
    };
    world.insert_resource(clock);
}

/// Unix milliseconds now (0 if the clock is before 1970).
fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
