//! M21 21.33: the SDK's engine-wide calls. Logs carry their level in-band (`log::decode` gives it
//! back); clocks come from the world, or from the tick context where the backend has none;
//! dilation, settings and input-map edits are recorded as commands and a signal, and bad ones
//! record nothing.

use concordia_core::id::{DeterministicIdGen, IdSource};
use concordia_reflect::Reflect;
use concordia_reflect::wire::WireColumn;
use concordia_script_guest::protocol::log::decode;
use concordia_script_guest::protocol::{
    Batch, Command, GameClock, HostWorld, Target, TickContext, Value,
};
use concordia_script_guest::{InputMapEdit, InputMapOp, LogLevel, RunCtx, UserSettings};

fn tick() -> TickContext {
    TickContext {
        tick: 9,
        dt: 0.25 / 60.0,
        time: 2.0,
        seed: 1,
    }
}

#[test]
fn logs_carry_their_level() {
    let batch = Batch::default();
    let mut lines = Vec::new();
    let mut sink = |line: &str| lines.push(line.to_owned());
    let mut ctx = RunCtx::new(tick(), &batch, &mut sink);
    ctx.log("plain");
    ctx.error("bad");
    ctx.warning("odd");
    ctx.log_at(LogLevel::Verbose, "detail");
    drop(ctx);
    let decoded: Vec<(LogLevel, &str)> = lines.iter().map(|l| decode(l)).collect();
    assert_eq!(
        decoded,
        [
            (LogLevel::Info, "plain"),
            (LogLevel::Error, "bad"),
            (LogLevel::Warning, "odd"),
            (LogLevel::Verbose, "detail"),
        ]
    );
    assert_eq!(lines[0], "plain", "info lines are unchanged");
}

#[test]
fn clocks_come_from_the_world_or_the_tick() {
    let batch = Batch::default();
    let mut sink = |_: &str| {};
    let world = HostWorld {
        clock: GameClock {
            game_time: 1.5,
            unpaused_time: 2.0,
            real_time: 4.0,
            real_dt: 1.0 / 60.0,
            time_dilation: 0.25,
        },
        ..HostWorld::default()
    };
    let ctx = RunCtx::new(tick(), &batch, &mut sink).with_world(&world);
    assert_eq!(ctx.game_time_seconds(), 1.5);
    assert_eq!(ctx.unpaused_time_seconds(), 2.0);
    assert_eq!(ctx.real_time_seconds(), 4.0);
    assert_eq!((ctx.ticks_msec(), ctx.ticks_usec()), (4000, 4_000_000));
    assert_eq!(ctx.time_dilation(), 0.25);
    assert_eq!(ctx.real_dt(), 1.0 / 60.0);

    let mut sink = |_: &str| {};
    let native = RunCtx::new(tick(), &batch, &mut sink);
    let clock = native.clock();
    assert_eq!(
        (clock.game_time, clock.real_time),
        (2.0, 2.0),
        "the tick's time"
    );
    assert_eq!(clock.time_dilation, 1.0);
}

fn edit(value: &Value) -> InputMapEdit {
    assert_eq!(value.name, InputMapEdit::type_info().name);
    let column = WireColumn::from_bytes(InputMapEdit::type_info(), 1, value.data.clone()).unwrap();
    column.read(0).unwrap()
}

#[test]
fn dilation_settings_and_input_edits_are_recorded() {
    let batch = Batch::default();
    let mut sink = |_: &str| {};
    let mut ctx = RunCtx::new(tick(), &batch, &mut sink);
    ctx.set_time_dilation(0.5).unwrap();
    assert!(ctx.set_time_dilation(f32::NAN).is_err());
    let settings = UserSettings {
        frame_rate_limit: 30.0,
        ..UserSettings::default()
    };
    ctx.apply_user_settings_unsaved(&settings).unwrap();
    let bad = UserSettings {
        frame_rate_limit: -1.0,
        ..UserSettings::default()
    };
    assert!(ctx.apply_user_settings_unsaved(&bad).is_err());
    assert!(ctx.apply_user_settings(&bad).is_err());
    ctx.apply_user_settings(&settings).unwrap();
    let id: concordia_core::id::EntityId = DeterministicIdGen::new(7).next_id().unwrap();
    ctx.edit_input_map(id, InputMapOp::RemoveAction("debug_fly".into()))
        .unwrap();
    let commands = ctx.finish().commands;
    assert_eq!(commands.len(), 5, "{commands:?}");
    assert_eq!(commands[0], Command::SetTimeDilation(0.5));
    assert_eq!(
        commands[1],
        Command::ApplySettings(Box::new(settings.clone()))
    );
    assert_eq!(
        commands[2],
        Command::ApplySettings(Box::new(settings.clone()))
    );
    assert!(
        matches!(&commands[3], Command::Save(op) if op.name() == "write-settings"),
        "ApplySettings saves too"
    );
    match &commands[4] {
        Command::Signal(Target::Entity(target), value) => {
            assert_eq!(*target, id);
            assert_eq!(edit(value).op, InputMapOp::RemoveAction("debug_fly".into()));
        }
        other => panic!("not a signal: {other:?}"),
    }
}
