//! Reading and editing profiles and position queries (M23b 23b.3, ADR-0304): `ai.profile_read`,
//! `ai.query_read` and `ai.file_edit`, which keeps the file's comments and layout.

use std::collections::{BTreeMap, BTreeSet};

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method};
use concordia_command::Actor;
use concordia_reflect::{Reflect, validate_json};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::loading::{PROFILE_EXTENSION, load_tree};
use crate::profile_check::{impossible, problems_of};
use crate::settings::{Action, Following};
use crate::{
    BbType, Calls, Interest, Moves, NodeKind, PROFILE_FORMAT, Perceiver, PositionQuery, Profile,
    ProfileProblem, TaskKind, TurnPool,
};

const QUERY_EXTENSION: &str = ".query.ron";

/// Read a behavior profile as a form shows it: what the file says, the value each setting has
/// when it says nothing, and what its brains offer. Unlike play, it also reads a profile whose
/// numbers make no sense, so they can be put right.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiProfileRead;

/// Parameters of `ai.profile_read`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AiProfileReadParams {
    /// The `.profile.ron`'s project path.
    pub path: String,
}

/// What a brain asks of a profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.BrainOffer")]
pub struct BrainOffer {
    /// The keys it declares.
    pub keys: BTreeMap<String, BbType>,
    /// The actions it asks for by name.
    pub actions: Vec<String>,
}

/// Result of `ai.profile_read`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiProfileReadResult {
    /// The file: only what it sets.
    pub profile: Value,
    /// Each setting's value when nothing sets it: `moves`, `senses`, `interest`, `lost_sight`,
    /// `give_up`, `calls`, `pool` and `action`.
    pub defaults: Value,
    /// What each brain named in it offers (left out: one that doesn't load; see `problems`).
    pub brains: BTreeMap<String, BrainOffer>,
    /// What to put right, as `ai.profile_check` finds it.
    pub problems: Vec<ProfileProblem>,
}

impl Method for AiProfileRead {
    const NAME: &'static str = "ai.profile_read";
    const MUTATES: bool = false;
    type Params = AiProfileReadParams;
    type Result = AiProfileReadResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: AiProfileReadParams,
    ) -> Result<AiProfileReadResult, ApiError> {
        let (_, profile) = read::<Profile>(engine, &p.path, PROFILE_EXTENSION)?;
        let layers = std::iter::once(&profile.settings).chain(profile.variants.values());
        let mut paths: BTreeSet<&String> = layers.filter_map(|l| l.brain.as_ref()).collect();
        paths.insert(&profile.brain);
        let offers = paths.into_iter().filter_map(|path| {
            let offer = offer(&load_tree(engine, path).ok()?);
            Some((path.clone(), offer))
        });
        Ok(AiProfileReadResult {
            brains: offers.collect(),
            problems: problems_of(engine, &profile),
            profile: to_json(&profile)?,
            defaults: defaults(),
        })
    }
}

fn offer(tree: &crate::BehaviorTree) -> BrainOffer {
    let asked = tree.nodes.iter().filter_map(|node| match &node.kind {
        NodeKind::Task(TaskKind::Act { action, .. }) => Some(action.clone()),
        _ => None,
    });
    let actions: BTreeSet<String> = asked.collect();
    BrainOffer {
        keys: tree.keys.clone(),
        actions: actions.into_iter().collect(),
    }
}

/// What the engine does where no layer says.
fn defaults() -> Value {
    let following = Following::default();
    json!({
        "moves": Moves::default(),
        "senses": Perceiver::default(),
        "interest": Interest::default(),
        "lost_sight": following.lost_sight,
        "give_up": {
            "after_seconds": following.after_seconds,
            "beyond_home": following.beyond_home,
            "rest_seconds": following.rest_seconds,
        },
        "calls": Calls::default(),
        "pool": TurnPool::default(),
        "action": Action::default(),
    })
}

/// Read a position query (`.query.ron`) as JSON, every setting written out. `ai.query_run` tries
/// it for an actor in play.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiQueryRead;

/// Parameters of `ai.query_read`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AiQueryReadParams {
    /// The `.query.ron`'s project path.
    pub path: String,
}

/// Result of `ai.query_read`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiQueryReadResult {
    /// The query.
    pub query: Value,
    /// The first mistake in it, if any.
    pub problem: Option<String>,
}

impl Method for AiQueryRead {
    const NAME: &'static str = "ai.query_read";
    const MUTATES: bool = false;
    type Params = AiQueryReadParams;
    type Result = AiQueryReadResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: AiQueryReadParams,
    ) -> Result<AiQueryReadResult, ApiError> {
        let (_, query) = read::<PositionQuery>(engine, &p.path, QUERY_EXTENSION)?;
        Ok(AiQueryReadResult {
            problem: query.validate().err().map(|e| e.to_string()),
            query: to_json(&query)?,
        })
    }
}

/// Change settings in a behavior profile (`.profile.ron`) or a position query (`.query.ron`) as
/// one undo step. The rest of the file keeps its text, comments too. A value the file's type
/// doesn't allow, or that no actor can have, is refused and nothing is written. During play,
/// actors take an edited file at once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiFileEdit;

/// One change in a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.FileChange")]
#[serde(deny_unknown_fields)]
pub struct FileChange {
    /// Where, as a JSON Pointer: `/settings/moves/walk`, `/variants/brave/keys/worry`, or
    /// `/filters/-` for a new last item. Settings on the way are made as needed.
    pub at: String,
    /// The new value, in the form `ai.profile_read` gives (null: take it out, so the default or
    /// the layer below holds).
    #[serde(default)]
    pub value: Value,
}

/// Parameters of `ai.file_edit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AiFileEditParams {
    /// The file's project path.
    pub path: String,
    /// The changes, made in order.
    pub changes: Vec<FileChange>,
    /// Who is editing (default: the session's actor).
    pub actor: Option<Actor>,
}

/// Result of `ai.file_edit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiFileEditResult {
    /// Whether the file differs.
    pub changed: bool,
    /// What `ai.profile_check` finds in a profile now.
    pub problems: Vec<ProfileProblem>,
}

impl Method for AiFileEdit {
    const NAME: &'static str = "ai.file_edit";
    const MUTATES: bool = true;
    type Params = AiFileEditParams;
    type Result = AiFileEditResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: AiFileEditParams,
    ) -> Result<AiFileEditResult, ApiError> {
        if p.path.ends_with(QUERY_EXTENSION) {
            let changed = edit::<PositionQuery>(engine, ctx, &p, QUERY_EXTENSION, |_, now| {
                now.validate().map_err(|e| e.to_string())
            })?;
            return Ok(AiFileEditResult {
                changed: changed.1,
                problems: Vec::new(),
            });
        }
        let (profile, changed) = edit(engine, ctx, &p, PROFILE_EXTENSION, new_nonsense)?;
        Ok(AiFileEditResult {
            changed,
            problems: problems_of(engine, &profile),
        })
    }
}

/// Refuses what no actor can have, unless the profile had it before.
fn new_nonsense(was: &Profile, now: &Profile) -> Result<(), String> {
    if now.format != PROFILE_FORMAT {
        return Err(format!("this engine reads format {PROFILE_FORMAT}"));
    }
    let known = impossible(was);
    let new = impossible(now).into_iter().find(|p| !known.contains(p));
    new.map_or(Ok(()), |p| Err(format!("{}: {}", p.at, p.problem)))
}

/// Makes the changes; gives the new value and whether the file differs.
fn edit<T: Reflect + Serialize + DeserializeOwned + PartialEq>(
    engine: &mut Engine,
    ctx: &CallCtx,
    p: &AiFileEditParams,
    extension: &str,
    check: impl Fn(&T, &T) -> Result<(), String>,
) -> Result<(T, bool), ApiError> {
    let (text, was) = read::<T>(engine, &p.path, extension)?;
    let mut json = to_json(&was)?;
    for (i, change) in p.changes.iter().enumerate() {
        let at = format!("/changes/{i}");
        put(&mut json, &change.at, &change.value).map_err(|why| invalid(&at, why))?;
    }
    let wrong = |why: String| invalid("/changes", why);
    let clean = without_nulls(json);
    validate_json(&clean, T::type_info()).map_err(|e| wrong(e.to_string()))?;
    let now: T = serde_json::from_value(clean).map_err(|e| wrong(e.to_string()))?;
    check(&was, &now).map_err(wrong)?;
    // The same settings keep the same text, however it writes them.
    if now == was {
        return Ok((now, false));
    }
    let text = concordia_scene::write_document_over(&text, &now)
        .map_err(|e| invalid("/changes", e.to_string()))?;
    let label = format!("Edit {}", p.path);
    let changed = engine.write_text(ctx, &label, &p.path, extension, &text)?;
    Ok((now, changed))
}

fn invalid(at: &str, why: String) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, why).at(at)
}

/// The file's text, and what it says.
fn read<T: Reflect + DeserializeOwned>(
    engine: &Engine,
    path: &str,
    extension: &str,
) -> Result<(String, T), ApiError> {
    let text = engine
        .read_text(path, extension)
        .map_err(|e| e.at("/path"))?;
    let text = text.ok_or_else(|| invalid("/path", format!("{path}: no such file")))?;
    let value = concordia_scene::read_document(&text)
        .map_err(|e| invalid("/path", format!("{path}: {e}")))?;
    Ok((text, value))
}

fn to_json(value: &impl Serialize) -> Result<Value, ApiError> {
    serde_json::to_value(value).map_err(|e| invalid("/path", e.to_string()))
}

/// Leaves out struct fields that hold nothing: a missing field and a null one mean the same.
fn without_nulls(value: Value) -> Value {
    match value {
        Value::Object(fields) => {
            let held = fields.into_iter().filter(|(_, v)| !v.is_null());
            Value::Object(held.map(|(k, v)| (k, without_nulls(v))).collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(without_nulls).collect()),
        other => other,
    }
}

/// Puts `value` at `pointer` in `root`, making objects on the way; null takes out what is there.
fn put(root: &mut Value, pointer: &str, value: &Value) -> Result<(), String> {
    let Some(path) = pointer.strip_prefix('/') else {
        return Err(format!("{pointer:?} must start with /"));
    };
    let mut steps: Vec<String> = path
        .split('/')
        .map(|s| s.replace("~1", "/").replace("~0", "~"))
        .collect();
    let last = steps.pop().unwrap_or_default();
    let mut here = root;
    for step in steps {
        if here.is_null() {
            *here = Value::Object(Map::new());
        }
        here = match here {
            Value::Object(fields) => {
                if value.is_null() && !fields.contains_key(&step) {
                    return Ok(());
                }
                fields.entry(step).or_insert(Value::Null)
            }
            Value::Array(items) => {
                let item = step.parse().ok().and_then(|i: usize| items.get_mut(i));
                item.ok_or_else(|| format!("{pointer}: no item {step}"))?
            }
            _ => return Err(format!("{pointer}: {step:?} is in a plain value")),
        };
    }
    if here.is_null() {
        *here = Value::Object(Map::new());
    }
    match here {
        Value::Object(fields) if value.is_null() => drop(fields.remove(&last)),
        Value::Object(fields) => drop(fields.insert(last, value.clone())),
        Value::Array(items) if last == "-" => items.push(value.clone()),
        Value::Array(items) => {
            let at: Option<usize> = last.parse().ok().filter(|i| *i < items.len());
            let at = at.ok_or_else(|| format!("{pointer}: no item {last}"))?;
            match value.is_null() {
                true => drop(items.remove(at)),
                false => items[at] = value.clone(),
            }
        }
        _ => return Err(format!("{pointer}: {last:?} is in a plain value")),
    }
    Ok(())
}
