//! The module's processors over engine batches (M5 5.8): what each reads from its signals, beyond
//! the oracle suites, which test the translated methods alone.

use concordia_core::id::{DeterministicIdGen, IdSource};
use concordia_reflect::Reflect;
use concordia_reflect::wire::{ColumnWriter, WireColumn};
use concordia_script_guest::protocol::{Batch, Column, Command, SignalColumn, TickContext};
use concordia_script_guest::{EntityId, Target, run_module, value};
use grove_port::GroveModule;
use grove_port::door::{Door, Opened};
use grove_port::engine::{AudioEmitter, ContactBegan};
use grove_port::sound::Play;
use serde::Serialize;
use serde::de::DeserializeOwned;

fn ids(n: usize) -> Vec<EntityId> {
    let mut ids = DeterministicIdGen::new(7);
    (0..n).map(|_| ids.next_id().unwrap()).collect()
}

/// `values` as one wire column.
fn column<T: Reflect + Serialize>(values: &[T]) -> Vec<u8> {
    let mut w = ColumnWriter::new(T::type_info(), values.len()).unwrap();
    for (row, v) in values.iter().enumerate() {
        w.write(row, v).unwrap();
    }
    w.finish().unwrap().into_bytes()
}

/// A one-row batch of `component` on `id`, with `signals` delivered as (target, payload).
fn batch<C: Reflect + Serialize, S: Reflect + Serialize>(
    id: EntityId,
    component: &C,
    signals: &[(EntityId, S)],
) -> Batch {
    let payloads: Vec<&S> = signals.iter().map(|(_, s)| s).collect();
    let mut w = ColumnWriter::new(S::type_info(), payloads.len()).unwrap();
    for (row, s) in payloads.iter().enumerate() {
        w.write(row, *s).unwrap();
    }
    Batch {
        ids: vec![id],
        columns: vec![Column {
            name: C::type_info().name.to_owned(),
            data: column(std::slice::from_ref(component)),
        }],
        signals: vec![SignalColumn {
            name: S::type_info().name.to_owned(),
            targets: signals.iter().map(|(t, _)| *t).collect(),
            data: w.finish().unwrap().into_bytes(),
        }],
    }
}

/// Runs `processor` over `batch` at 60 Hz: the one row of `C` it wrote, and its commands.
fn run<C: Reflect + DeserializeOwned>(processor: &str, batch: &Batch) -> (C, Vec<Command>) {
    let tick = TickContext {
        tick: 1,
        dt: 1.0 / 60.0,
        time: 1.0 / 60.0,
        seed: 1,
    };
    let out = run_module::<GroveModule>(processor, tick, batch, &mut |_| {}).unwrap();
    let name = C::type_info().name;
    let written = out.writes.iter().find(|c| c.name == name).unwrap();
    let row = WireColumn::from_bytes(C::type_info(), 1, written.data.clone())
        .unwrap()
        .read(0)
        .unwrap();
    (row, out.commands)
}

/// `body_entered` is the trigger's: a contact delivered to the trigger opens the door; one
/// delivered to the door itself doesn't.
#[test]
fn a_door_opens_on_its_triggers_contact_only() {
    let [door_id, trigger, hinge, body] = ids(4).try_into().unwrap();
    let door = Door {
        hinge: Some(hinge),
        trigger: Some(trigger),
        ..Door::default()
    };
    let contact = ContactBegan {
        other: body,
        sensor: true,
    };
    let (opened, commands) = run::<Door>(
        "grove.door",
        &batch(door_id, &door, &[(trigger, contact.clone())]),
    );
    assert!(opened.is_open, "{opened:?}");
    assert!(
        commands.contains(&Command::Signal(
            Target::Entity(door_id),
            value(&Opened { open: true }).unwrap()
        )),
        "{commands:?}"
    );
    let (shut, commands) = run::<Door>("grove.door", &batch(door_id, &door, &[(door_id, contact)]));
    assert!(!shut.is_open, "{shut:?}");
    assert!(commands.is_empty(), "{commands:?}");
}

/// Several `Play`s to one emitter in a tick are one, restarting if any asks to.
#[test]
fn any_restarting_play_restarts_the_cue() {
    let [emitter_id] = ids(1).try_into().unwrap();
    let emitter = AudioEmitter {
        playing: true,
        ..AudioEmitter::default()
    };
    let plays = [
        (emitter_id, Play { from_start: false }),
        (emitter_id, Play { from_start: true }),
    ];
    let (after, commands) =
        run::<AudioEmitter>("grove.sound", &batch(emitter_id, &emitter, &plays));
    assert!(!after.playing, "off this tick to restart: {after:?}");
    assert_eq!(
        commands,
        [Command::Signal(
            Target::Entity(emitter_id),
            value(&Play { from_start: true }).unwrap()
        )]
    );
}

/// The engine's own `AudioEmitter` column goes through `grove.sound` whole: the mirror reads it
/// (a stale copy without M21 21.60's `pitch` and `bus` fails the processor) and writes its pitch
/// and bus back unchanged.
#[test]
fn the_engines_audio_emitter_round_trips_through_the_sound_processor() {
    let [emitter_id] = ids(1).try_into().unwrap();
    let mut engine = concordia_script_guest::protocol::audio::AudioEmitter::playing(
        "builtin:cue/chime".parse().unwrap(),
    );
    engine.playing = false;
    engine.pitch = 0.5;
    engine.bus = Some("sfx".into());
    let plays = [(emitter_id, Play { from_start: false })];
    let (after, _) = run::<concordia_script_guest::protocol::audio::AudioEmitter>(
        "grove.sound",
        &batch(emitter_id, &engine, &plays),
    );
    assert!(after.playing, "the play started it: {after:?}");
    assert_eq!((after.pitch, after.bus.as_deref()), (0.5, Some("sfx")));
}
