//! Running a plugin's system: the guest SDK's run context around [`Plugin::run`].

use concordia_script_guest::RunCtx;
use concordia_script_protocol::{Batch, RunOutput, TickContext};

use crate::Plugin;

/// Runs `plugin`'s system `system` on `batch` (as `run_module` does for a script module); log
/// lines go to `log`.
pub fn run_plugin(
    plugin: &dyn Plugin,
    system: &str,
    tick: TickContext,
    batch: &Batch,
    log: &mut dyn FnMut(&str),
) -> Result<RunOutput, String> {
    let mut ctx = RunCtx::new(tick, batch, log);
    plugin.run(system, &mut ctx)?;
    Ok(ctx.finish())
}
