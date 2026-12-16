//! The addon's `sub_emitter_event` (M21 21.56): an emitter's particles spawning into another
//! emitter of the system, Niagara's Generate/Receive Event. The receiver stops spawning on its
//! own and spawns at the sender's deaths (Sparx death events) or, for continuous events, at its
//! live particles each step (location events).

use concordia_interchange::{IxParticles, IxSpawn, IxSpawnEvent, Severity};

use super::C;
use super::draft::SubEvent;
use crate::map::view::MappedNode;

/// The most particles a pool may hold.
const MOST: f64 = 4_194_304.0;

/// Points each event's receiver at its sender; an unknown, self or repeated receiver is reported.
pub(super) fn apply(
    emitters: &mut [IxParticles],
    events: Vec<(String, SubEvent)>,
    out: &mut MappedNode,
) {
    let mut taken: Vec<String> = Vec::new();
    for (sender, event) in events {
        let found = emitters
            .iter()
            .position(|p| p.name == event.target && p.name != sender);
        let Some(index) = found else {
            let why = format!(
                "the system has no other emitter `{}` to spawn into",
                event.target
            );
            out.note(
                Severity::Dropped,
                C,
                &event.at,
                "nova:sub_emitter_event",
                why,
            );
            continue;
        };
        if taken.contains(&event.target) {
            let why = format!(
                "`{}` already spawns from another event; Sparx emitters spawn from one source",
                event.target
            );
            out.note(
                Severity::Dropped,
                C,
                &event.at,
                "nova:sub_emitter_event",
                why,
            );
            continue;
        }
        taken.push(event.target.clone());
        let (amount, life) = emitters
            .iter()
            .find(|p| p.name == sender)
            .map_or((1, 1.0), |p| (p.amount, p.lifetime));
        let receiver = &mut emitters[index];
        receiver.amount = event
            .pool
            .unwrap_or_else(|| pool(&event, amount, life, receiver.lifetime));
        receiver.spawn = Some(IxSpawn::FromEmitter {
            emitter: sender,
            count: event.count.min(64),
            on: event.on,
        });
        if event.count > 64 {
            let why = format!("Sparx spawns at most 64 per event, not {}", event.count);
            out.note(
                Severity::Approximated,
                C,
                &event.at,
                "nova:sub_emitter_event",
                why,
            );
        }
    }
}

/// The addon's own pool estimate: particles alive at once in the receiver.
fn pool(event: &SubEvent, amount: u32, life: f64, child_life: f64) -> u32 {
    let amount = f64::from(amount);
    let alive = match (event.on, event.rate) {
        (IxSpawnEvent::Location, Some(rate)) => amount * rate * child_life * 1.25,
        _ => amount * f64::from(event.count) * (1.0 + (child_life / life.max(1e-3)).ceil()),
    };
    alive.ceil().clamp(1.0, MOST) as u32
}
