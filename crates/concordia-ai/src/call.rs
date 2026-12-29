//! Calls (M23a 23a.3, ADR-0300): an actor or the game calls out a topic, and those in range who
//! answer it hear of it after a short, varied delay. Topics are only names to the engine.

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_core::rng::{SimRng, processor_seed};
use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use concordia_terra::{Phase, Schedule, SystemCtx, View, processor};
use serde::{Deserialize, Serialize};

use crate::agent::thinking;
use crate::engine::{THINK, base_seed, stream};
use crate::perception::SENSE;
use crate::{Agent, BbValue, Blackboard, Brain, Member, Memory, Remembered, Sense};

/// The `ai.calls` processor's name.
pub const CALLS: &str = "ai.calls";

/// How an actor calls and answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Calls", category = "AI", default)]
#[serde(default)]
pub struct Calls {
    /// Metres its own calls carry. Walls don't stop them.
    pub range: f32,
    /// The topics it answers.
    pub answers: BTreeMap<String, bool>,
    /// The shortest and longest delay before it answers, in seconds.
    pub delay: (f32, f32),
    /// Whether it calls out what it answers, for others to hear.
    pub pass_on: bool,
    /// Whether answering puts it in the caller's group, if it has none.
    pub join: bool,
}

impl Default for Calls {
    fn default() -> Self {
        Self {
            range: 20.0,
            answers: BTreeMap::new(),
            delay: (0.2, 1.0),
            pass_on: false,
            join: false,
        }
    }
}

/// Signal on a caller: it called out. Raised by the `Call` task, or by the game (a dinner bell).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, name = "ai.Called", category = "AI", default)]
#[serde(default)]
pub struct AiCalled {
    /// What about: only the game knows what it means.
    pub topic: String,
    /// Where from (none: the caller's place).
    pub position: Option<[f32; 3]>,
    /// Whom it is about.
    pub about: Option<EntityId>,
    /// Where the caller believes that is.
    pub about_position: Option<[f32; 3]>,
    /// Metres it carries (0: the caller's `ai.Calls` range).
    pub range: f32,
    /// Who called first, when it is passed on.
    pub origin: Option<EntityId>,
    /// The tick it was first called, when it is passed on.
    pub raised: u64,
}

/// A call an actor will answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct HeardCall {
    /// The call.
    pub call: AiCalled,
    /// Whom it heard it from.
    pub from: EntityId,
    /// The tick it answers.
    pub due: u64,
}

/// A call an actor has heard, so it doesn't answer it again when others pass it on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct KnownCall {
    /// The topic.
    pub topic: String,
    /// Who called first.
    pub origin: EntityId,
    /// When.
    pub raised: u64,
}

/// What an actor has heard (added with the first call it answers).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Heard", category = "AI", default)]
pub struct Heard {
    /// Calls it hasn't answered yet.
    pub waiting: Vec<HeardCall>,
    /// The latest call of each topic from each caller.
    pub known: Vec<KnownCall>,
}

impl Heard {
    /// Whether this call is news; notes it.
    fn is_news(&mut self, topic: &str, origin: EntityId, raised: u64) -> bool {
        let known = self.known.iter_mut();
        match known
            .into_iter()
            .find(|k| k.topic == topic && k.origin == origin)
        {
            Some(k) if k.raised >= raised => false,
            Some(k) => {
                k.raised = raised;
                true
            }
            None => {
                self.known.push(KnownCall {
                    topic: topic.to_owned(),
                    origin,
                    raised,
                });
                true
            }
        }
    }
}

/// Adds `ai.calls` to `PostPhysics`, after `ai.sense` and before `ai.think`.
pub(crate) fn add_calls(schedule: &mut Schedule) {
    schedule.add_processor(
        processor(CALLS, Phase::PostPhysics)
            .reads::<Calls>()
            .reads::<Heard>()
            .reads::<Transform>()
            .reads::<Agent>()
            .reads::<Brain>()
            .reads::<Member>()
            .writes::<Memory>()
            .writes::<Blackboard>()
            .receives::<AiCalled>()
            .reads_resource::<SimRng>()
            .after(SENSE)
            .before(THINK)
            .run(run_calls),
    );
}

/// Everyone who could hear or call.
struct Ears {
    calls: BTreeMap<EntityId, Calls>,
    at: BTreeMap<EntityId, Vec3>,
    able: BTreeSet<EntityId>,
}

fn run_calls(view: &mut View<'_>, ctx: &SystemCtx<'_>) {
    let raised = view
        .signals::<AiCalled>()
        .map(<[_]>::to_vec)
        .unwrap_or_default();
    let mut before: BTreeMap<EntityId, Heard> = BTreeMap::new();
    if let Ok(q) = view.query::<&Heard>() {
        q.for_each(|id, h| {
            before.insert(id, h.clone());
        });
    }
    if raised.is_empty() && before.values().all(|h| h.waiting.is_empty()) {
        return;
    }
    let ears = ears(view);
    let mut heard = before.clone();
    for (caller, call) in &raised {
        hear(view, ctx, &ears, *caller, call, &mut heard);
    }
    let mut due: BTreeMap<EntityId, Vec<HeardCall>> = BTreeMap::new();
    for (id, h) in &mut heard {
        if !ears.able.contains(id) {
            h.waiting.clear();
        }
        h.known.retain(|k| view.contains(k.origin));
        let (now, later) = std::mem::take(&mut h.waiting)
            .into_iter()
            .partition(|w| w.due <= ctx.tick.0);
        h.waiting = later;
        let now: Vec<HeardCall> = now;
        if !now.is_empty() {
            due.insert(*id, now);
        }
    }
    answer(view, &ears, &due, ctx.tick.0);
    if let Ok(commands) = view.commands() {
        for (id, h) in heard {
            if before.get(&id) != Some(&h) {
                commands.insert(id, h);
            }
        }
    }
}

fn ears(view: &mut View<'_>) -> Ears {
    let mut calls = BTreeMap::new();
    if let Ok(q) = view.query::<&Calls>() {
        q.for_each(|id, c| {
            calls.insert(id, c.clone());
        });
    }
    let mut at = BTreeMap::new();
    if let Ok(q) = view.query::<&Transform>() {
        q.for_each(|id, t| {
            at.insert(id, t.translation);
        });
    }
    Ears {
        calls,
        at,
        able: thinking(view),
    }
}

/// Notes `call` for everyone in range who answers its topic and hasn't heard it.
fn hear(
    view: &View<'_>,
    ctx: &SystemCtx<'_>,
    ears: &Ears,
    caller: EntityId,
    call: &AiCalled,
    heard: &mut BTreeMap<EntityId, Heard>,
) {
    let own = call.position.map(Vec3::from_array);
    let Some(from) = own.or_else(|| ears.at.get(&caller).copied()) else {
        return;
    };
    let range = match call.range > 0.0 {
        true => call.range,
        false => ears.calls.get(&caller).cloned().unwrap_or_default().range,
    };
    let origin = call.origin.unwrap_or(caller);
    let first = match call.origin {
        Some(_) => call.raised,
        None => ctx.tick.0,
    };
    for (id, settings) in &ears.calls {
        let answers = settings.answers.get(&call.topic) == Some(&true);
        let near = ears.at.get(id).is_some_and(|p| p.distance(from) <= range);
        if !answers || !near || *id == caller || *id == origin || !ears.able.contains(id) {
            continue;
        }
        let h = heard.entry(*id).or_default();
        if h.is_news(&call.topic, origin, first) {
            h.waiting.push(HeardCall {
                call: AiCalled {
                    position: Some(from.to_array()),
                    origin: Some(origin),
                    raised: first,
                    ..call.clone()
                },
                from: caller,
                due: ctx.tick.0 + delay(view, ctx, *id, settings.delay),
            });
        }
    }
}

/// Ticks until `id` answers: seeded, at least one.
fn delay(view: &View<'_>, ctx: &SystemCtx<'_>, id: EntityId, (least, most): (f32, f32)) -> u64 {
    let seed = processor_seed(base_seed(view), ctx.tick.0, CALLS);
    let least = least.max(0.0);
    let extra = (most - least).max(0.0) * SimRng::new(seed).fork(stream(id)).next_f32();
    (((least + extra) / ctx.dt).round() as u64).max(1)
}

/// Tells each hearer what it heard: its `call` keys, what it now believes, and what follows.
fn answer(view: &mut View<'_>, ears: &Ears, due: &BTreeMap<EntityId, Vec<HeardCall>>, tick: u64) {
    if due.is_empty() {
        return;
    }
    let ids: Vec<EntityId> = due.keys().copied().collect();
    if let Ok(q) = view.query::<&mut Blackboard>() {
        q.for_each_of(&ids, |id, bb| {
            for heard in &due[&id] {
                write_call(bb, heard);
            }
        });
    }
    if let Ok(q) = view.query::<&mut Memory>() {
        q.for_each_of(&ids, |id, memory| {
            for heard in &due[&id] {
                believe(memory, id, &heard.call, tick);
            }
        });
    }
    let mut groups: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    if let Ok(q) = view.query::<&Member>() {
        q.for_each(|id, m| {
            if let Some(g) = m.group {
                groups.insert(id, g);
            }
        });
    }
    let Ok(commands) = view.commands() else {
        return;
    };
    for (id, heard) in due {
        let Some(settings) = ears.calls.get(id) else {
            continue;
        };
        for h in heard {
            if settings.pass_on {
                let passed = AiCalled {
                    position: None,
                    range: 0.0,
                    ..h.call.clone()
                };
                commands.signal(*id, passed);
            }
        }
        let joins = heard.iter().find_map(|h| groups.get(&h.from));
        if let Some(group) = joins.filter(|_| settings.join && !groups.contains_key(id)) {
            let member = Member {
                group: Some(*group),
                role: None,
            };
            commands.insert(*id, member);
        }
    }
}

/// Writes the `call` keys a tree declares.
fn write_call(bb: &mut Blackboard, heard: &HeardCall) {
    let point = |p: Option<[f32; 3]>| p.map_or(BbValue::None, BbValue::Vec3);
    let about = heard.call.about.map_or(BbValue::None, BbValue::Entity);
    let keys = [
        ("call", BbValue::Text(heard.call.topic.clone())),
        ("call_from", BbValue::Entity(heard.from)),
        ("call_position", point(heard.call.position)),
        ("call_about", about),
        ("call_about_position", point(heard.call.about_position)),
    ];
    for (key, value) in keys {
        // A tree that doesn't declare a key doesn't want it.
        let _ = bb.set(key, value);
    }
}

/// Remembers whom the call was about, where the caller believed it was, unless the hearer has
/// sensed it itself since.
fn believe(memory: &mut Memory, me: EntityId, call: &AiCalled, tick: u64) {
    let (Some(about), Some(position)) = (call.about, call.about_position) else {
        return;
    };
    let known = memory.entries.iter().find(|e| e.entity == about);
    if about == me || known.is_some_and(|e| e.last_tick >= call.raised) {
        return;
    }
    memory.entries.retain(|e| e.entity != about);
    memory.entries.push(Remembered {
        entity: about,
        position,
        sense: Sense::Told,
        strength: 1.0,
        last_tick: tick,
    });
    memory.entries.sort_by_key(|e| e.entity);
}
