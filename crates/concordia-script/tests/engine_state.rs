//! Engine-wide state from a script run (M21 21.33): log lines keep their level; the clocks a run
//! reads are the world's as the tick began; a time-dilation command changes the clock's scale
//! from the next tick (clamped as Unreal clamps it); applied settings become the world's
//! `AppliedSettings`.

use std::sync::Arc;

use concordia_script::conformance::Rig;
use concordia_script::protocol::{AppliedSettings, LogLevel};
use concordia_script::{ModuleSource, ScriptBackend, ScriptModule, TestBackend};
use concordia_script_guest::{Module, ModuleDesc, Phase, RunCtx, UserSettings, processor};
use concordia_terra::SimClock;

/// Logs at every level and its clocks each tick; dilates time on tick 0 (to 50, clamped) and
/// tick 1 (to 0.5); applies settings on tick 2.
struct Prober;

impl Module for Prober {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "p".into(),
            version: 1,
            processors: vec![processor("p.probe", Phase::PostPhysics).build()],
            ..ModuleDesc::default()
        }
    }

    fn run(_: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let c = ctx.clock();
        let line = format!(
            "tick {} dilation {} dt {:.6} real {:.6} unpaused {:.6}",
            ctx.tick(),
            c.time_dilation,
            ctx.dt(),
            c.real_time,
            c.unpaused_time
        );
        ctx.log(&line);
        match ctx.tick() {
            0 => {
                ctx.error("an error");
                ctx.warning("a warning");
                ctx.log_at(LogLevel::VeryVerbose, "fine");
                ctx.set_time_dilation(50.0)?;
            }
            1 => ctx.set_time_dilation(0.5)?,
            2 => ctx.apply_user_settings_unsaved(&UserSettings {
                resolution_scale: 0.75,
                ..UserSettings::default()
            })?,
            _ => {}
        }
        Ok(())
    }
}

fn load() -> Arc<dyn ScriptModule> {
    TestBackend::new()
        .link::<Prober>()
        .load(&ModuleSource::Linked("p".into()))
        .unwrap()
}

#[test]
fn logs_keep_their_level_and_commands_change_the_clock_and_settings() {
    let mut rig = Rig::with_host(load(), 1, &[], |_| {});
    rig.step(4);
    assert!(rig.host.faults().is_empty(), "{:?}", rig.host.faults());
    let logs = rig.host.logs();
    let levels: Vec<(LogLevel, &str)> = logs
        .iter()
        .filter(|l| l.tick == 0)
        .map(|l| (l.level, l.message.as_str()))
        .skip(1)
        .collect();
    assert_eq!(
        levels,
        [
            (LogLevel::Error, "an error"),
            (LogLevel::Warning, "a warning"),
            (LogLevel::VeryVerbose, "fine"),
        ]
    );
    let probes: Vec<&str> = logs
        .iter()
        .filter(|l| l.message.starts_with("tick"))
        .map(|l| l.message.as_str())
        .collect();
    assert_eq!(
        probes,
        [
            "tick 0 dilation 1 dt 0.016667 real 0.000000 unpaused 0.000000",
            "tick 1 dilation 20 dt 0.333333 real 0.016667 unpaused 0.016667",
            "tick 2 dilation 0.5 dt 0.008333 real 0.033333 unpaused 0.350000",
            "tick 3 dilation 0.5 dt 0.008333 real 0.050000 unpaused 0.358333",
        ],
        "50 clamps to 20; each change applies from the next tick"
    );
    assert_eq!(
        rig.world.resource::<SimClock>().unwrap().time_scale.get(),
        0.5
    );
    let applied = rig.world.resource::<AppliedSettings>().unwrap();
    assert_eq!(
        (applied.generation, applied.settings.resolution_scale),
        (1, 0.75)
    );
}
