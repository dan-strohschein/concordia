//! Behaviour traces → replays and assertions: a Godot trace capture becomes an
//! [`IxBehaviorTrace`], and bindings turn it into a `.replay.ron` (the inputs) and a
//! `.playtest.ron` (assertions over the sampled values), in `concordia-replay`'s formats.

use std::collections::BTreeMap;

use concordia_assert::{Dur, Expr, Pred, builder};
use concordia_input::{ActionState, ActionValue};
use concordia_interchange::{
    Basis, IxBehaviorTrace, IxCoordSys, IxId, IxTraceFrame, IxTraceSample,
};
use concordia_reflect::Reflect;
use concordia_replay::{InputChange, Playtest, Replay, ReplayHeader};
use serde::{Deserialize, Serialize};

use crate::error::TranslateError;

/// Which entities a binding reads (the assertion language's selectors).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Select {
    /// `tag("..")`: entities with this tag (fields read through `any`).
    Tag(String),
    /// `name("..")`.
    Name(String),
    /// `id("..")`.
    Id(String),
    /// `with(..)`: entities with this component (fields read through `any`).
    With(String),
}

impl Select {
    /// The assertion selector.
    pub fn sel(&self) -> concordia_assert::Sel {
        use concordia_assert::Sel;
        match self {
            Self::Tag(t) => Sel::Tag(t.clone()),
            Self::Name(n) => Sel::Name(n.clone()),
            Self::Id(i) => Sel::Id(i.clone()),
            Self::With(c) => Sel::With(c.clone()),
        }
    }
}

/// How one sampled value reads in the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PropertyBinding {
    /// The entity (or entities, with `any`).
    pub select: Select,
    /// `Component.field` (vectors get `.x`, `.y`, `.z`).
    pub field: String,
    /// Allowed difference (0: exact).
    #[serde(default)]
    pub tolerance: f64,
    /// A position, converted from the trace's space to engine space.
    #[serde(default)]
    pub position: bool,
    /// A rotation quaternion `[x, y, z, w]`, converted from the trace's space and asserted per
    /// component, either sign matching (q and −q are one rotation; M5 5.12).
    #[serde(default)]
    pub rotation: bool,
}

/// The space a trace's positions and rotations are in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum TraceSpace {
    /// Godot: metres, Y up, right-handed (the engine's own).
    #[default]
    Godot,
    /// Unreal: centimetres, Z up, left-handed (a PIE trace, M5 5.12).
    Unreal,
}

impl TraceSpace {
    fn coords(self) -> IxCoordSys {
        match self {
            Self::Godot => IxCoordSys::GODOT,
            Self::Unreal => IxCoordSys::UNREAL,
        }
    }
}

/// How one trace event reads in the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct EventBinding {
    /// The engine signal type.
    pub signal: String,
    /// Ticks early or late it may come.
    #[serde(default)]
    pub window: u64,
}

/// `<name>.bindings.ron`: how a trace's keys read in the imported scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TraceBindings {
    /// The scene the playtest runs on.
    pub scene: String,
    /// The trace's space (Godot unless said).
    #[serde(default)]
    pub space: TraceSpace,
    /// Sampled keys.
    #[serde(default)]
    pub properties: BTreeMap<String, PropertyBinding>,
    /// Event names.
    #[serde(default)]
    pub events: BTreeMap<String, EventBinding>,
    /// Keys left out on purpose.
    #[serde(default)]
    pub ignore: Vec<String>,
}

impl TraceBindings {
    /// Reads bindings RON.
    pub fn read(text: &str) -> Result<Self, TranslateError> {
        concordia_scene::read_document(text)
            .map_err(|e| TranslateError::document("trace bindings", e))
    }
}

/// A trace key that became no assertion, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Unconverted {
    /// The key.
    pub key: String,
    /// Why.
    pub reason: String,
}

/// What one assertion checks, for diffs (`<name>.expected.ron`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Expectation {
    /// The assertion's canonical text.
    pub assertion: String,
    /// The value it reads (the witness key).
    pub subject: String,
    /// Godot's value.
    pub expected: f64,
    /// The allowed difference.
    pub tolerance: f64,
    /// The frame.
    pub tick: u64,
}

/// A playtest's expectations.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Expectations {
    /// One per numeric assertion, in order.
    pub assertions: Vec<Expectation>,
}

impl Expectations {
    /// Reads RON.
    pub fn read(text: &str) -> Result<Self, TranslateError> {
        concordia_scene::read_document(text)
            .map_err(|e| TranslateError::document("expectations", e))
    }

    /// Canonical RON.
    pub fn to_ron(&self) -> Result<String, TranslateError> {
        concordia_scene::write_document(self)
            .map_err(|e| TranslateError::document("expectations", e))
    }
}

/// A converted trace.
#[derive(Debug, Clone, PartialEq)]
pub struct Converted {
    /// The inputs.
    pub replay: Replay,
    /// The assertions, over the replay.
    pub playtest: Playtest,
    /// What the numeric assertions expect.
    pub expectations: Expectations,
    /// Keys with no assertion.
    pub unconverted: Vec<Unconverted>,
}

/// The trace object carrying the capture's length (an [`IxBehaviorTrace`] has no length field).
const TRACE_OBJECT: &str = "trace";
/// Its property: the frame count, on the last frame.
const FRAME_COUNT: &str = "frame_count";
/// The trace object's event list property.
const EVENTS: &str = "events";

/// Reads a Godot trace capture (`tools/godot-oracle`'s `trace` kind) and its scripted inputs
/// (`<physics tick> <action> press|release` lines). Inputs become 1.0 (press) and 0.0
/// (release) on their frame; each sample key becomes a property of the `trace` object.
pub fn read_godot_trace(
    json: &str,
    inputs: Option<&str>,
) -> Result<IxBehaviorTrace, TranslateError> {
    let bad = |m: String| TranslateError::Trace(m);
    let doc: serde_json::Value =
        serde_json::from_str(json).map_err(|e| bad(format!("not JSON: {e}")))?;
    if doc.get("kind").and_then(|k| k.as_str()) != Some("trace") {
        return Err(bad("not a trace capture (kind must be \"trace\")".into()));
    }
    let hz = positive(&doc, "hz")?;
    let frames = positive(&doc, "frames")?;
    let mut by_tick: BTreeMap<u64, IxTraceFrame> = BTreeMap::new();
    let samples = doc
        .get("samples")
        .and_then(|s| s.as_array())
        .ok_or_else(|| bad("samples must be a list".into()))?;
    for (i, sample) in samples.iter().enumerate() {
        let (tick, values) =
            sample_values(sample).map_err(|m| bad(format!("samples[{i}]: {m}")))?;
        frame(&mut by_tick, tick).samples.extend(values);
    }
    frame(&mut by_tick, frames)
        .samples
        .push(trace_sample(FRAME_COUNT, frames.into()));
    for (n, line) in inputs.unwrap_or("").lines().enumerate() {
        if let Some((tick, action, value)) =
            input_line(line).map_err(|m| bad(format!("inputs line {}: {m}", n + 1)))?
        {
            frame(&mut by_tick, tick).inputs.insert(action, value);
        }
    }
    Ok(IxBehaviorTrace {
        id: IxId(trace_id(&doc)),
        name: "godot trace".into(),
        tick_rate_hz: hz as f64,
        frames: by_tick.into_values().collect(),
    })
}

fn positive(doc: &serde_json::Value, key: &str) -> Result<u64, TranslateError> {
    doc.get(key)
        .and_then(serde_json::Value::as_u64)
        .filter(|v| *v > 0)
        .ok_or_else(|| TranslateError::Trace(format!("{key} must be a whole number above 0")))
}

fn frame(by_tick: &mut BTreeMap<u64, IxTraceFrame>, tick: u64) -> &mut IxTraceFrame {
    by_tick.entry(tick).or_insert_with(|| IxTraceFrame {
        tick,
        inputs: BTreeMap::new(),
        samples: Vec::new(),
    })
}

fn trace_sample(key: &str, value: serde_json::Value) -> IxTraceSample {
    IxTraceSample {
        object: IxId(TRACE_OBJECT.into()),
        property_path: key.into(),
        value,
    }
}

/// `godot-trace:<version>`, or `unreal-trace:<version>` for a PIE trace (its `unreal` key).
fn trace_id(doc: &serde_json::Value) -> String {
    let version = |v: &serde_json::Value| v.as_str().unwrap_or("unknown").to_owned();
    match (doc.get("godot"), doc.get("unreal")) {
        (_, Some(u)) => format!("unreal-trace:{}", version(u)),
        (g, None) => format!("godot-trace:{}", g.map_or("unknown".into(), version)),
    }
}

/// One sample: its frame and keyed values.
fn sample_values(sample: &serde_json::Value) -> Result<(u64, Vec<IxTraceSample>), String> {
    let map = sample.as_object().ok_or("not an object")?;
    let tick = map
        .get("frame")
        .and_then(serde_json::Value::as_u64)
        .ok_or("frame must be a whole number")?;
    let values = map
        .iter()
        .filter(|(k, _)| k.as_str() != "frame")
        .map(|(k, v)| trace_sample(k, v.clone()))
        .collect();
    Ok((tick, values))
}

/// `<tick> <action> press|release`; blank lines and `#` comments are `None`.
fn input_line(line: &str) -> Result<Option<(u64, String, f64)>, String> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return Ok(None);
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    let [tick, action, verb] = words.as_slice() else {
        return Err(format!(
            "expected `<tick> <action> press|release`, got {line:?}"
        ));
    };
    let tick: u64 = tick
        .parse()
        .ok()
        .filter(|t| *t > 0)
        .ok_or_else(|| format!("tick {tick:?} must be a whole number from 1"))?;
    let value = match *verb {
        "press" => 1.0,
        "release" => 0.0,
        other => return Err(format!("{other:?} is not press or release")),
    };
    Ok(Some((tick, (*action).to_owned(), value)))
}

/// Converts a trace: inputs into a replay's input changes (Godot physics tick n is the
/// engine's tick n - 1), and bound samples into playtest assertions over that replay.
pub fn convert(
    trace: &IxBehaviorTrace,
    bindings: &TraceBindings,
    replay_path: &str,
) -> Result<Converted, TranslateError> {
    let ticks = frame_count(trace);
    let mut out = Converted {
        replay: replay(trace, bindings, ticks)?,
        playtest: Playtest {
            scene: bindings.scene.clone(),
            max_ticks: ticks,
            inputs: Vec::new(),
            replay: Some(replay_path.to_owned()),
            assertions: Vec::new(),
        },
        expectations: Expectations::default(),
        unconverted: Vec::new(),
    };
    let mut unbound = std::collections::BTreeSet::new();
    for frame in &trace.frames {
        for sample in frame.samples.iter().filter(|s| s.object.0 == TRACE_OBJECT) {
            let key = sample.property_path.as_str();
            if key == FRAME_COUNT || bindings.ignore.iter().any(|i| i == key) {
                continue;
            }
            if key == EVENTS {
                events(&mut out, bindings, frame.tick, &sample.value, &mut unbound);
            } else if sample.value.is_string() {
                unbound.insert((
                    key.to_owned(),
                    "a string: no assertion form (compare it in an oracle suite)".to_owned(),
                ));
            } else if let Some(b) = bindings.properties.get(key) {
                let space = bindings.space;
                property(
                    &mut out,
                    key,
                    (b, space),
                    frame.tick,
                    &sample.value,
                    &mut unbound,
                );
            } else {
                unbound.insert((key.to_owned(), "no binding in the .bindings.ron".to_owned()));
            }
        }
    }
    out.unconverted = unbound
        .into_iter()
        .map(|(key, reason)| Unconverted { key, reason })
        .collect();
    Ok(out)
}

fn frame_count(trace: &IxBehaviorTrace) -> u64 {
    trace
        .frames
        .iter()
        .flat_map(|f| &f.samples)
        .find(|s| s.object.0 == TRACE_OBJECT && s.property_path == FRAME_COUNT)
        .and_then(|s| s.value.as_u64())
        .or_else(|| trace.frames.iter().map(|f| f.tick).max())
        .unwrap_or(0)
}

/// The replay: the trace's inputs as press/hold and release/rest changes, no hashes (Godot
/// recorded none; `assert.eval` reruns with `force`).
fn replay(
    trace: &IxBehaviorTrace,
    bindings: &TraceBindings,
    ticks: u64,
) -> Result<Replay, TranslateError> {
    let hz = trace.tick_rate_hz;
    if !(hz.is_finite() && hz >= 1.0 && hz.fract() == 0.0 && hz <= f64::from(u32::MAX)) {
        return Err(TranslateError::Trace(format!(
            "tick rate {hz} is not a whole number of hertz"
        )));
    }
    let mut changes: BTreeMap<u64, BTreeMap<String, ActionState>> = BTreeMap::new();
    for frame in trace.frames.iter().filter(|f| !f.inputs.is_empty()) {
        if frame.tick == 0 || frame.tick > ticks {
            return Err(TranslateError::Trace(format!(
                "input at tick {} is outside the trace's {ticks} frames",
                frame.tick
            )));
        }
        for (action, value) in &frame.inputs {
            let down = *value != 0.0;
            let edge = ActionState {
                pressed: down,
                just_pressed: down,
                just_released: !down,
                value: ActionValue::Button(down),
            };
            let settled = ActionState {
                just_pressed: false,
                just_released: false,
                ..edge
            };
            changes
                .entry(frame.tick - 1)
                .or_default()
                .insert(action.clone(), edge);
            if frame.tick < ticks {
                changes
                    .entry(frame.tick)
                    .or_default()
                    .entry(action.clone())
                    .or_insert(settled);
            }
        }
    }
    Ok(Replay {
        version: concordia_replay::VERSION_1,
        header: ReplayHeader {
            engine: format!("{} (converted)", trace.id.0),
            platform: None,
            manifest_hash: None,
            scene: bindings.scene.clone(),
            scene_hash: "0".repeat(64),
            seed: 0,
            rate_hz: hz as u32,
            threads: 1,
            checkpoint_every: u32::try_from(ticks).unwrap_or(u32::MAX).max(1),
            modules: Vec::new(),
            recorded_by: "translate.oracle".into(),
            task: None,
        },
        ticks,
        inputs: changes
            .into_iter()
            .map(|(tick, actions)| InputChange {
                tick,
                actions,
                text: Vec::new(),
                events: Vec::new(),
            })
            .collect(),
        external: Vec::new(),
        checkpoints: Vec::new(),
        hashes: Vec::new(),
    })
}

/// `after f - w ticks, within 2w ticks: event("Signal")` per event name.
fn events(
    out: &mut Converted,
    bindings: &TraceBindings,
    tick: u64,
    value: &serde_json::Value,
    unbound: &mut std::collections::BTreeSet<(String, String)>,
) {
    for name in value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
    {
        let Some(b) = bindings.events.get(name) else {
            unbound.insert((format!("events.{name}"), "no event binding".into()));
            continue;
        };
        let p = builder::event(b.signal.as_str());
        let a = if b.window == 0 {
            builder::at(Dur::Ticks(tick), p)
        } else {
            builder::after(
                Dur::Ticks(tick.saturating_sub(b.window)),
                builder::within(Dur::Ticks(b.window * 2), p),
            )
        };
        out.playtest.assertions.push(a.to_string());
    }
}

/// `at f ticks: field >= v - t and field <= v + t` per number (per axis for vectors).
fn property(
    out: &mut Converted,
    key: &str,
    (b, space): (&PropertyBinding, TraceSpace),
    tick: u64,
    value: &serde_json::Value,
    unbound: &mut std::collections::BTreeSet<(String, String)>,
) {
    let numbers: Components = match value {
        serde_json::Value::Bool(v) => {
            flag(out, b, tick, *v);
            return;
        }
        serde_json::Value::Number(n) => Components {
            values: n
                .as_f64()
                .map(|v| vec![(String::new(), v)])
                .unwrap_or_default(),
            anchor: None,
        },
        serde_json::Value::Array(items) => match vector(items, b, space) {
            Some(v) => v,
            None => {
                let what = match b.rotation {
                    true => "a rotation that is not a usable [x, y, z, w] quaternion",
                    false => "a list that is not a 2- or 3-vector",
                };
                unbound.insert((key.to_owned(), what.into()));
                return;
            }
        },
        _ => {
            unbound.insert((
                key.to_owned(),
                "not a number, bool or vector: no assertion form".into(),
            ));
            return;
        }
    };
    let anchor = numbers
        .anchor
        .as_ref()
        .map(|a| lhs(b, &format!("{}{a}", b.field)));
    for (axis, v) in numbers.values {
        let field = format!("{}{axis}", b.field);
        let lhs = lhs(b, &field);
        let subject = lhs.to_string();
        let near = |v: f64| match b.tolerance > 0.0 {
            true => lhs
                .clone()
                .ge(v - b.tolerance)
                .and(lhs.clone().le(v + b.tolerance)),
            false => lhs.clone().equals(v),
        };
        // A quaternion is compared with the sign that makes its anchor component ≥ 0: q and
        // −q are one rotation.
        let pred = match &anchor {
            Some(a) => (a.clone().ge(0.0).and(near(v))).or(a.clone().lt(0.0).and(near(-v + 0.0))),
            None => near(v),
        };
        let assertion = builder::at(Dur::Ticks(tick), pred).to_string();
        out.expectations.assertions.push(Expectation {
            assertion: assertion.clone(),
            subject,
            expected: v,
            tolerance: b.tolerance,
            tick,
        });
        out.playtest.assertions.push(assertion);
    }
}

/// `at f ticks: field` (or `!field`): a boolean has no diff to report.
fn flag(out: &mut Converted, b: &PropertyBinding, tick: u64, value: bool) {
    let lhs = lhs(b, &b.field);
    let pred = if value { Pred::Is(lhs) } else { !Pred::Is(lhs) };
    out.playtest
        .assertions
        .push(builder::at(Dur::Ticks(tick), pred).to_string());
}

/// The binding's field, read through `any` for selectors that may match several entities.
fn lhs(b: &PropertyBinding, field: &str) -> Expr {
    match b.select {
        Select::Tag(_) | Select::With(_) => builder::any(b.select.sel(), field),
        _ => builder::field(b.select.sel(), field),
    }
}

/// A sample's numbers by field suffix (`.x`…), and for a quaternion the suffix whose sign
/// picks between q and −q.
struct Components {
    values: Vec<(String, f64)>,
    anchor: Option<String>,
}

/// `[x, y(, z(, w))]` → (`.x`, x)…, positions and rotations moved from the trace's space to
/// the engine's. A quaternion's sign is set so its largest component (w on a tie), the anchor,
/// is positive; its magnitude is at least ½, so its sign tells q from −q.
fn vector(
    items: &[serde_json::Value],
    b: &PropertyBinding,
    space: TraceSpace,
) -> Option<Components> {
    let v: Vec<f64> = items
        .iter()
        .map(serde_json::Value::as_f64)
        .collect::<Option<_>>()?;
    let basis = || Basis::between(&space.coords(), &IxCoordSys::ENGINE).ok();
    let mut anchor = None;
    let v = match (v.as_slice(), b.position, b.rotation) {
        ([x, y, z, w], false, true) => {
            let len = (x * x + y * y + z * z + w * w).sqrt();
            if !(len.is_finite() && len > 1e-6) {
                return None;
            }
            let q = basis()?.rotation([*x, *y, *z, *w]);
            let i = anchor_index(q);
            anchor = Some(format!(".{}", AXES[i]));
            let sign = if q[i] < 0.0 { -1.0 } else { 1.0 };
            q.iter().map(|c| c * sign + 0.0).collect()
        }
        ([x, y, z], true, false) => basis()?.point([*x, *y, *z]).to_vec(),
        ([_, _] | [_, _, _], false, false) => v,
        _ => return None,
    };
    let values = AXES
        .iter()
        .zip(v)
        .map(|(a, n)| (format!(".{a}"), n))
        .collect();
    Some(Components { values, anchor })
}

const AXES: [&str; 4] = ["x", "y", "z", "w"];

/// The component of unit quaternion `q` that decides its sign: w when |w| ≥ ½, else the
/// largest (a unit quaternion always has one ≥ ½).
fn anchor_index(q: [f64; 4]) -> usize {
    if q[3].abs() >= 0.5 {
        return 3;
    }
    (0..4)
        .max_by(|&a, &b| q[a].abs().total_cmp(&q[b].abs()))
        .unwrap_or(3)
}
