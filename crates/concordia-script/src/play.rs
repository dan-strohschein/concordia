//! Script hosts in a play world: their processors, then one system that emits their logs.

use concordia_reflect::TypeRegistry;
use concordia_terra::{NetRunRole, Phase, Schedule, SystemCtx, World, system};

use crate::{ScriptError, ScriptHost, Templates};

/// Adds every host's processors to `schedule` in order (faulted ones get a fresh start), then a
/// Presentation-phase system named `emit_logs` that emits their logs in the same order.
pub fn schedule_hosts(
    hosts: &[ScriptHost],
    registry: &TypeRegistry,
    templates: &Templates,
    schedule: &mut Schedule,
    emit_logs: &str,
) -> Result<(), ScriptError> {
    if hosts.is_empty() {
        return Ok(());
    }
    for host in hosts {
        host.enable_all();
        for processor in host.processors(registry, templates)? {
            schedule.add_processor(processor);
        }
    }
    let hosts = hosts.to_vec();
    let emit = system(emit_logs, move |_: &mut World, _: &SystemCtx<'_>| {
        hosts.iter().for_each(ScriptHost::emit_logs);
    });
    schedule.add_in(Phase::Presentation, emit);
    Ok(())
}

/// Runs every host's `EndPlay` processors once on `world` as play ends (M21 21.111, ADR-0546;
/// Unreal's `AActor::EndPlay`), at the clock's tick, then emits their logs. Their commands apply
/// as a tick's do; asset commands join the world's queue for the assets module to apply before
/// it reports leaks. Does nothing when no host declares one.
pub fn run_end_play(
    hosts: &[ScriptHost],
    registry: &TypeRegistry,
    templates: &Templates,
    world: &mut World,
    jobs: &concordia_core::jobs::JobSystem,
) -> Result<(), ScriptError> {
    let mut schedule = Schedule::new();
    for host in hosts {
        for processor in host.end_play_processors(registry, templates)? {
            schedule.add_processor(processor);
        }
    }
    if schedule.names().is_empty() {
        return Ok(());
    }
    let role = world.resource::<NetRunRole>().copied().unwrap_or_default();
    schedule
        .set_net_role(role)
        .plan(world)
        .map_err(|e| ScriptError::EndPlay(e.to_string()))?;
    let clock = world.resource::<concordia_terra::SimClock>().copied();
    let dt_exact = clock.map_or(0.0, |c| 1.0 / f64::from(c.rate.hz()));
    let ctx = SystemCtx {
        jobs,
        tick: clock.map_or(concordia_core::time::Tick(0), |c| c.tick),
        dt: dt_exact as f32,
        dt_exact,
        role,
        predicted: concordia_terra::PredictedRun::No,
    };
    schedule.run(world, &ctx);
    hosts.iter().for_each(ScriptHost::emit_logs);
    Ok(())
}
