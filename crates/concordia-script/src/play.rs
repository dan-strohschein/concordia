//! Script hosts in a play world: their processors, then one system that emits their logs.

use concordia_reflect::TypeRegistry;
use concordia_terra::{Phase, Schedule, SystemCtx, World, system};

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
