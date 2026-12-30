//! Behavior profiles (M23a 23a.6, ADR-0303): one small file says how a kind of actor behaves.
//! `ai.profiles` stacks the layers (the profile, everyone's variants, the actor's variants, its
//! overrides) and fills the actor's AI components from the result.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use concordia_terra::{Phase, Schedule, View, Without, processor};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::engine::Trees;
use crate::loading::Inbox;
use crate::settings::{Parts, Settings, reads_parts};
use crate::{Agent, BbValue, Blackboard, Brain, PREPARE};

/// The `ai.profiles` processor's name.
pub const PROFILES: &str = "ai.profiles";

/// The format this engine reads.
pub const PROFILE_FORMAT: u32 = 1;

/// A `.profile.ron`: how a kind of actor behaves.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Profile")]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// The file's format: 1.
    pub format: u32,
    /// The brain (`.bt.ron` or `.graph.ron`); many profiles may share one.
    pub brain: String,
    /// Its settings.
    #[serde(default)]
    pub settings: Settings,
    /// Named changes to them, which scripts put on and take off.
    #[serde(default)]
    pub variants: BTreeMap<String, Settings>,
}

impl Profile {
    /// The settings with `variants` (those it has, in their order) and then `overrides` over them.
    pub fn resolve<'a>(
        &self,
        variants: impl IntoIterator<Item = &'a String>,
        overrides: &Settings,
    ) -> Settings {
        let mut settings = self.base();
        for variant in variants.into_iter().filter_map(|v| self.variants.get(v)) {
            settings.put_over(variant);
        }
        settings.put_over(overrides);
        settings
    }

    /// The lowest layer.
    fn base(&self) -> Settings {
        let mut settings = self.settings.clone();
        settings.brain.get_or_insert_with(|| self.brain.clone());
        settings
    }

    /// Every brain it may use.
    pub(crate) fn brains(&self) -> impl Iterator<Item = &String> {
        let changed = std::iter::once(&self.settings).chain(self.variants.values());
        std::iter::once(&self.brain).chain(changed.filter_map(|s| s.brain.as_ref()))
    }
}

/// Variants every actor puts on, under its own: difficulty, say. A profile without one of them
/// ignores it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Variants", category = "AI", default)]
#[serde(default, deny_unknown_fields)]
pub struct Variants {
    /// Their names, lowest first.
    pub variants: Vec<String>,
}

/// What an actor's layers gave it last (added by `ai.profiles`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Given", category = "AI", default)]
pub struct Given {
    /// The profile.
    pub profile: String,
    /// Everyone's variants, then its own.
    pub variants: Vec<String>,
    /// Its overrides.
    pub overrides: Settings,
    /// All of them together.
    pub settings: Settings,
    /// Blackboard values still to be written (unset: to be cleared).
    pub due: BTreeMap<String, BbValue>,
}

/// The profiles loaded for play.
#[derive(Debug, Clone, Default)]
pub struct Profiles {
    by_path: Arc<BTreeMap<String, Result<Profile, String>>>,
    /// Grows when a file is edited during play.
    pub(crate) revision: u64,
}

impl Profiles {
    /// Loaded profiles, or why they didn't load, by project path.
    pub fn new(by_path: BTreeMap<String, Result<Profile, String>>) -> Self {
        Self {
            by_path: Arc::new(by_path),
            revision: 0,
        }
    }

    /// The profile at `path`, or why there is none.
    pub fn get(&self, path: &str) -> Result<&Profile, String> {
        match self.by_path.get(path) {
            Some(Ok(profile)) => Ok(profile),
            Some(Err(reason)) => Err(format!("{path} didn't load: {reason}")),
            None => Err(format!(
                "no profile {path} is loaded; list profiles that first appear in play in [ai] preload"
            )),
        }
    }
}

/// Adds `ai.profiles` to `PostPhysics`, before `ai.prepare`. Edited files arrive through `inbox`.
pub(crate) fn add_profiles(schedule: &mut Schedule, inbox: Option<Arc<Inbox>>) {
    let mut warned = BTreeSet::new();
    let mut revision = 0;
    let mut applied = 0;
    schedule.add_processor(
        reads_parts!(processor(PROFILES, Phase::PostPhysics))
            .reads::<Agent>()
            .reads::<Variants>()
            .writes::<Given>()
            .writes::<Blackboard>()
            .reads_resource::<Trees>()
            .reads_resource::<Profiles>()
            .before(PREPARE)
            .server_only()
            .run(move |view: &mut View<'_>, _| {
                offer_new_keys(view, &mut applied);
                deliver_keys(view, &mut warned);
                refill_changed(view, &mut warned, &mut revision);
                if let Some(loaded) = inbox.as_ref().and_then(|i| i.take())
                    && let Ok(commands) = view.commands()
                {
                    commands.world(move |world| loaded.put_in(world));
                }
            }),
    );
}

/// Offers the profile's values for keys that a brain applied during play now declares.
fn offer_new_keys(view: &mut View<'_>, applied: &mut u64) {
    let trees = view.resource::<Trees>().cloned().unwrap_or_default();
    if std::mem::replace(applied, trees.revision()) == trees.revision() {
        return;
    }
    let Ok(query) = view.query::<(&Brain, &mut Given)>() else {
        return;
    };
    query.for_each(|_, (brain, given)| {
        let (Some(old), Ok(new)) = (trees.replaced(&brain.tree), trees.get(&brain.tree)) else {
            return;
        };
        let fresh = |key: &String| new.keys.contains_key(key) && !old.keys.contains_key(key);
        let values = given.settings.keys.iter().filter(|(key, _)| fresh(key));
        let values: Vec<_> = values.map(|(k, v)| (k.clone(), v.clone())).collect();
        given.due.extend(values);
    });
}

/// Writes the blackboard values that waited for their actor's brain to be in place.
fn deliver_keys(view: &mut View<'_>, warned: &mut BTreeSet<String>) {
    let trees = view.resource::<Trees>().cloned().unwrap_or_default();
    let Ok(query) = view.query::<(&Brain, &mut Blackboard, &mut Given)>() else {
        return;
    };
    query.for_each(|id, (brain, bb, given)| {
        if given.due.is_empty() {
            return;
        }
        let Ok(tree) = trees.get(&brain.tree) else {
            return;
        };
        if bb.keys != tree.keys {
            bb.rebase(tree);
        }
        for (key, value) in std::mem::take(&mut given.due) {
            if value == BbValue::None && !bb.keys.contains_key(&key) {
                continue;
            }
            if let Err(error) = bb.set(&key, value)
                && warned.insert(format!("{}/{key}", given.profile))
            {
                tracing::warn!(target: "concordia::ai", entity = %id, profile = %given.profile, %error, "this key of the profile is ignored");
            }
        }
    });
}

/// Fills the actors whose layers changed, or all of them after a file was edited.
fn refill_changed(view: &mut View<'_>, warned: &mut BTreeSet<String>, revision: &mut u64) {
    let profiles = view.resource::<Profiles>().cloned().unwrap_or_default();
    let edited = std::mem::replace(revision, profiles.revision) != profiles.revision;
    let everyone = everyones_variants(view);
    let mut due: Vec<(EntityId, Agent, Option<Given>)> = Vec::new();
    if let Ok(q) = view.query_filtered::<&Agent, Without<Given>>() {
        q.for_each(|id, agent| {
            if !agent.profile.is_empty() {
                due.push((id, agent.clone(), None));
            }
        });
    }
    if let Ok(q) = view.query::<(&Agent, &Given)>() {
        q.for_each(|id, (agent, given)| {
            if !agent.profile.is_empty() && (edited || !given.is_from(agent, &everyone)) {
                due.push((id, agent.clone(), Some(given.clone())));
            }
        });
    }
    for (id, agent, given) in due {
        match profiles.get(&agent.profile) {
            Ok(profile) => {
                for variant in &agent.variants {
                    let unknown = format!("{}: {variant}", agent.profile);
                    if !profile.variants.contains_key(variant) && warned.insert(unknown) {
                        tracing::warn!(target: "concordia::ai", entity = %id, profile = %agent.profile, %variant, known = ?profile.variants.keys(), "the profile has no such variant");
                    }
                }
                refill(view, id, agent, given, &everyone, profile);
            }
            Err(reason) => {
                if warned.insert(agent.profile.clone()) {
                    tracing::warn!(target: "concordia::ai", entity = %id, %reason, "this actor keeps the settings it has");
                }
            }
        }
    }
}

/// The variants every actor puts on, in the order of the entities that name them.
fn everyones_variants(view: &mut View<'_>) -> Vec<String> {
    let mut named = BTreeMap::new();
    if let Ok(q) = view.query::<&Variants>() {
        q.for_each(|id, v| {
            named.insert(id, v.variants.clone());
        });
    }
    named.into_values().flatten().collect()
}

impl Given {
    /// Whether these are still the layers of `agent`.
    fn is_from(&self, agent: &Agent, everyone: &[String]) -> bool {
        self.profile == agent.profile
            && self.overrides == agent.overrides
            && self
                .variants
                .iter()
                .eq(everyone.iter().chain(&agent.variants))
    }

    /// Each setting in force, with the layer it came from.
    pub(crate) fn explain(&self, profile: &Profile) -> Vec<SettingNow> {
        let mut now = BTreeMap::new();
        let variants = self.variants.iter().filter_map(|name| {
            Some((
                format!("variant {name}"),
                profile.variants.get(name)?.clone(),
            ))
        });
        let layers = std::iter::once(("profile".to_owned(), profile.base()))
            .chain(variants)
            .chain([("override".to_owned(), self.overrides.clone())]);
        for (layer, settings) in layers {
            let value = serde_json::to_value(&settings).unwrap_or_default();
            leaves(String::new(), value, &mut |setting, value| {
                now.insert(setting, (value, layer.clone()));
            });
        }
        now.into_iter()
            .map(|(setting, (value, layer))| SettingNow {
                setting,
                value,
                layer,
            })
            .collect()
    }
}

/// One setting in force.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.SettingNow")]
pub struct SettingNow {
    /// Its path: `senses.sight_range`.
    pub setting: String,
    /// Its value.
    pub value: Value,
    /// The layer it came from: `profile`, `variant <name>` or `override`.
    pub layer: String,
}

/// Visits each setting of a layer. A choice counts as one, however much it holds.
fn leaves(path: String, value: Value, visit: &mut impl FnMut(String, Value)) {
    const WHOLE: [&str; 5] = [
        "lost_sight",
        "notices",
        "turn",
        "after_seconds",
        "beyond_home",
    ];
    let name = path.rsplit('.').next().unwrap_or_default();
    let whole = path != "moves.turn" && WHOLE.contains(&name) || path.starts_with("keys.");
    match value {
        Value::Object(fields) if !whole => {
            for (field, value) in fields {
                let path = match path.as_str() {
                    "" => field,
                    path => format!("{path}.{field}"),
                };
                leaves(path, value, visit);
            }
        }
        value => visit(path, value),
    }
}

/// Fills one actor. What a script changed on its components since the last time becomes an
/// override, so no layer hides it.
fn refill(
    view: &mut View<'_>,
    id: EntityId,
    mut agent: Agent,
    given: Option<Given>,
    everyone: &[String],
    profile: &Profile,
) {
    let now = Parts::of(view, id);
    let was = given.as_ref().map(|g| g.settings.parts());
    let was = was.unwrap_or_default();
    let mut edits = Settings::edits(&now, &was);
    let variants: Vec<String> = everyone.iter().chain(&agent.variants).cloned().collect();
    let planned = profile.resolve(&variants, &agent.overrides);
    edits.keys = edited_keys(&blackboard_values(view, id), given.as_ref(), &planned);
    agent.overrides.put_over(&edits);
    let settings = profile.resolve(&variants, &agent.overrides);
    let due = due_keys(given.as_ref(), &settings);
    let Ok(commands) = view.commands() else {
        return;
    };
    settings.parts().put_on(commands, id, &now, &was);
    commands.insert(
        id,
        Given {
            profile: agent.profile.clone(),
            variants,
            overrides: agent.overrides.clone(),
            settings,
            due,
        },
    );
    if edits != Settings::default() {
        commands.insert(id, agent);
    }
}

fn blackboard_values(view: &mut View<'_>, id: EntityId) -> BTreeMap<String, BbValue> {
    let mut values = BTreeMap::new();
    if let Ok(q) = view.query::<&Blackboard>() {
        q.for_each_of(&[id], |_, bb| values = bb.values.clone());
    }
    values
}

/// The keys that hold another value than the layers gave them. The first time, any value counts:
/// it was set on the actor itself.
fn edited_keys(
    now: &BTreeMap<String, BbValue>,
    given: Option<&Given>,
    planned: &Settings,
) -> BTreeMap<String, BbValue> {
    let was = given.map_or(&planned.keys, |g| &g.settings.keys);
    was.iter()
        .filter(|(key, _)| !given.is_some_and(|g| g.due.contains_key(*key)))
        .filter_map(|(key, was)| Some((key, was, now.get(key)?)))
        .filter(|(_, was, now)| was != now)
        .map(|(key, _, now)| (key.clone(), now.clone()))
        .collect()
}

/// The blackboard values to write: those that changed, and nothing for what no layer names now.
fn due_keys(given: Option<&Given>, settings: &Settings) -> BTreeMap<String, BbValue> {
    let mut due = given.map(|g| g.due.clone()).unwrap_or_default();
    let same_actor = given.is_some_and(|g| g.settings.brain == settings.brain);
    if let Some(given) = given {
        let was = &given.settings;
        let keys = was.keys.keys().filter(|k| !settings.keys.contains_key(*k));
        due.extend(keys.map(|k| (k.clone(), BbValue::None)));
        let gone = |name: &&String| !settings.interests.contains_key(*name);
        for name in was.interests.keys().filter(gone) {
            due.insert(name.clone(), BbValue::None);
            due.insert(format!("{name}_position"), BbValue::None);
        }
    }
    for (key, value) in &settings.keys {
        let had = given.and_then(|g| g.settings.keys.get(key));
        if !same_actor || had != Some(value) {
            due.insert(key.clone(), value.clone());
        }
    }
    due
}
