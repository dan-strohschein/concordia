//! Timers and signal links (M21 21.25): `IxTimer` → the engine's `Timer` (stopped until a script
//! starts it unless it autostarts), `IxSignalLink`s → `SignalLinks` with each target resolved to
//! its entity.

use concordia_scene::builtin::{PauseMode, PauseTick, SignalLink, SignalLinks};
use concordia_terra::Timer;

use super::ctx::{Ctx, entry};
use super::entity::{Lowered, named, not_mapped};
use super::flatten::FlatNode;
use super::script::{ScriptScope, resolve};
use crate::model::{IxPauseMode, IxSignalLink, IxTimer};
use crate::report::{ReportCategory, Severity, SourceRef};

/// A pause mode (M21 21.27): the engine's `PauseMode`, inherited by the subtree.
pub(crate) fn pause_mode(m: IxPauseMode) -> Lowered {
    let mode = match m {
        IxPauseMode::Pausable => PauseTick::Pausable,
        IxPauseMode::Always => PauseTick::Always,
        IxPauseMode::WhenPaused => PauseTick::WhenPaused,
        IxPauseMode::Disabled => PauseTick::Disabled,
    };
    Lowered::Mapped(vec![named(PauseMode { mode })])
}

/// A timer: counting from the start when it autostarts, else stopped (`done`) until started.
pub(crate) fn timer(t: &IxTimer, at: &SourceRef, ctx: &mut Ctx<'_>) -> Lowered {
    let built = match t.one_shot {
        true => Timer::once(t.wait_s as f32),
        false => Timer::repeating(t.wait_s as f32),
    };
    let mut timer = match built {
        Ok(timer) => timer,
        Err(e) => {
            return not_mapped(entry(
                Severity::Dropped,
                ReportCategory::Component,
                at.clone(),
                "Timer.wait_s",
                format!("a timer needs a positive, finite wait ({e}); none is made"),
            ));
        }
    };
    if !t.autostart {
        timer.done = true;
        ctx.report(entry(
            Severity::Info,
            ReportCategory::Component,
            at.clone(),
            "Timer.autostart",
            "the timer waits stopped (done) until a script starts it",
        ));
    }
    Lowered::Mapped(vec![named(timer)])
}

/// The node's signal links, each target resolved from `n`; a target naming no entity here is
/// reported and left out.
pub(crate) fn signal_links(
    links: &[IxSignalLink],
    n: &FlatNode,
    scope: &ScriptScope<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let mut out = SignalLinks::default();
    for link in links {
        match resolve(&link.target, Some(n), scope) {
            Some(target) => out.links.push(SignalLink {
                signal: link.signal.clone(),
                target,
                method: link.method.clone(),
                binds: link.binds.clone(),
                one_shot: link.one_shot,
                deferred: link.deferred,
            }),
            None => {
                ctx.report(entry(
                    Severity::Dropped,
                    ReportCategory::Script,
                    at.clone(),
                    "SignalLinks.target",
                    format!(
                        "signal {} goes to {:?}, which names no entity here; the link is left out",
                        link.signal, link.target
                    ),
                ));
            }
        }
    }
    Lowered::Mapped(vec![named(out)])
}
