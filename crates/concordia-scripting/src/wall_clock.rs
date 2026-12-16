//! The session's wall-clock start for scripts' dates (M21 21.37): read from the system clock once,
//! on the session's first tick, and logged as an external input; a replay reads the log instead,
//! so dates are the same on every run of a recording. Level travel carries it. The machine facts
//! (M21 21.58) are seeded and logged the same way.

use concordia_core::external::ExternalInputs;
use concordia_script::protocol::date::{WALL_CLOCK_SOURCE, WallClock};
use concordia_script::protocol::report::{MACHINE_SOURCE, MachineFacts, MachineGpu};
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
            seed_machine(world, ctx.tick.0, probe_machine);
        },
    )
}

/// Seeds `world`'s [`WallClock`] on `tick` unless it has one: from the recording in a replay,
/// otherwise from `now`, logged.
pub fn seed(world: &mut World, tick: u64, now: impl FnOnce() -> i64) {
    seed_logged(
        world,
        (tick, WALL_CLOCK_SOURCE),
        (WallClock::payload, WallClock::from_payload),
        || WallClock {
            origin_unix_ms: now(),
        },
    );
}

/// Seeds `world`'s [`MachineFacts`] on `tick` unless it has them (M21 21.58): from the recording
/// in a replay, otherwise from `probe` (given the renderer's [`MachineGpu`], if any), logged.
pub fn seed_machine(world: &mut World, tick: u64, probe: impl FnOnce(&str) -> MachineFacts) {
    let gpu = world
        .resource::<MachineGpu>()
        .map(|g| g.0.clone())
        .unwrap_or_default();
    seed_logged(
        world,
        (tick, MACHINE_SOURCE),
        (MachineFacts::payload, MachineFacts::from_payload),
        || probe(&gpu),
    );
}

/// This machine's facts, with `gpu` as the renderer named it.
pub fn probe_machine(gpu: &str) -> MachineFacts {
    use concordia_core::machine::{cpu_brand, os_name, os_version};
    MachineFacts {
        os: os_name(),
        os_version: os_version(),
        cpu: cpu_brand(),
        gpu: gpu.to_owned(),
    }
}

/// How a logged value is written and read back.
type Codec<T> = (fn(&T) -> String, fn(&str) -> Result<T, String>);

/// Seeds a once-per-session resource `T` read from outside the simulation: in a replay from the
/// record at (`tick`, `source`) (the default when missing or unreadable), otherwise from `live`,
/// logged there.
fn seed_logged<T: concordia_terra::Resource + Clone + Default>(
    world: &mut World,
    (tick, source): (u64, &str),
    (payload, from_payload): Codec<T>,
    live: impl FnOnce() -> T,
) {
    if world.resource::<T>().is_some() {
        return;
    }
    if world.resource::<ExternalInputs>().is_none() {
        world.insert_resource(ExternalInputs::default());
    }
    let Some(log) = world.resource_mut::<ExternalInputs>() else {
        return;
    };
    let value = match log.is_playback() {
        true => match log.recorded(tick, source).map(from_payload) {
            Some(Ok(value)) => value,
            Some(Err(e)) => {
                tracing::warn!(target: "concordia::script", source, error = %e, "recorded input unreadable; using the default");
                T::default()
            }
            None => T::default(),
        },
        false => {
            let value = live();
            log.apply(tick, source, &payload(&value));
            value
        }
    };
    world.insert_resource(value);
}

/// Unix milliseconds now (0 if the clock is before 1970).
fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
