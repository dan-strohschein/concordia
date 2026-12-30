//! `ai.profile_check` (M23a 23a.6): what is wrong, or looks wrong, in a behavior profile.

use std::collections::BTreeSet;

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::loading::{load_profile, load_query, load_tree};
use crate::settings::{Layer, Settings};
use crate::{BbType, BehaviorTree, Limit, LostSight, NodeKind, Profile, TaskKind};

/// Something wrong in a profile.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.ProfileProblem")]
pub struct ProfileProblem {
    /// Where: `settings.actions.bite`, or `variants.hard.moves.walk`.
    pub at: String,
    /// What, and what to do about it.
    pub problem: String,
}

/// Check a behavior profile and its variants against the brains they use: a missing brain, a key
/// it doesn't declare, an action it can't do or that reaches farther than the actor sees, values
/// that make no sense. Reads the files afresh; changes nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiProfileCheck;

/// Parameters of `ai.profile_check`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiProfileCheckParams {
    /// The `.profile.ron`'s project path.
    pub path: String,
}

/// Result of `ai.profile_check`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiProfileCheckResult {
    /// What to put right (empty: nothing found).
    pub problems: Vec<ProfileProblem>,
}

impl Method for AiProfileCheck {
    const NAME: &'static str = "ai.profile_check";
    const MUTATES: bool = false;
    type Params = AiProfileCheckParams;
    type Result = AiProfileCheckResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: AiProfileCheckParams,
    ) -> Result<AiProfileCheckResult, ApiError> {
        let profile = load_profile(engine, &p.path)
            .map_err(|why| ApiError::new(ApiErrorKind::InvalidParams, why).at("/path"))?;
        Ok(AiProfileCheckResult {
            problems: problems_of(engine, &profile),
        })
    }
}

/// Everything wrong in `profile`, its brains read from their files.
pub(crate) fn problems_of(engine: &Engine, profile: &Profile) -> Vec<ProfileProblem> {
    check_profile(profile, |path| load_brain(engine, path))
}

/// The brain at `path`, if it and every position query it names load.
fn load_brain(engine: &Engine, path: &str) -> Result<BehaviorTree, String> {
    let tree = load_tree(engine, path)?;
    for node in &tree.nodes {
        if let NodeKind::Task(TaskKind::FindPosition { query, .. }) = &node.kind {
            load_query(engine, query)?;
        }
    }
    Ok(tree)
}

/// Everything wrong in `profile`, whose brains `brain` loads. A variant's problems are only those
/// the profile doesn't have without it.
pub fn check_profile(
    profile: &Profile,
    brain: impl Fn(&str) -> Result<BehaviorTree, String>,
) -> Vec<ProfileProblem> {
    let mut problems = impossible(profile);
    let none = Settings::default();
    let base = profile.resolve([], &none);
    let known: BTreeSet<ProfileProblem> = check_layers(&base, &brain).into_iter().collect();
    problems.extend(known.iter().map(|p| p.under("settings")));
    for (name, variant) in &profile.variants {
        let at = format!("variants.{name}");
        let with = profile.resolve([name], &none);
        for problem in check_layers(&with, &brain) {
            if !known.contains(&problem) {
                problems.push(problem.under(&at));
            }
        }
        problems.extend(strangers(&base, variant).iter().map(|p| p.under(&at)));
    }
    problems
}

impl ProfileProblem {
    fn new(at: impl Into<String>, problem: impl Into<String>) -> Self {
        Self {
            at: at.into(),
            problem: problem.into(),
        }
    }

    fn under(&self, place: &str) -> Self {
        Self::new(format!("{place}.{}", self.at), self.problem.clone())
    }
}

/// Values no actor can have, in any layer; a profile with one doesn't load.
pub(crate) fn impossible(profile: &Profile) -> Vec<ProfileProblem> {
    let variants = profile.variants.iter();
    let layers = variants.map(|(name, layer)| (format!("variants.{name}"), layer));
    std::iter::once(("settings".to_owned(), &profile.settings))
        .chain(layers)
        .flat_map(|(place, layer)| {
            let wrong = impossible_numbers(layer);
            wrong.into_iter().map(move |p| p.under(&place))
        })
        .collect()
}

fn impossible_numbers(layer: &Settings) -> Vec<ProfileProblem> {
    let (moves, senses, calls) = (&layer.moves, &layer.senses, &layer.calls);
    let mut numbers: Vec<(String, Option<f32>)> = [
        ("moves.walk", moves.walk),
        ("moves.run", moves.run),
        ("moves.turn", moves.turn),
        ("senses.sight_range", senses.sight_range),
        ("senses.sight_fov", senses.sight_fov),
        ("senses.hearing_range", senses.hearing_range),
        ("senses.memory_seconds", senses.memory_seconds),
        ("senses.eye_height", senses.eye_height),
        ("calls.range", calls.range),
    ]
    .map(|(at, n)| (at.to_owned(), n))
    .into();
    let limit = |l: Option<Limit>| match l {
        Some(Limit::At(n)) => Some(n),
        _ => None,
    };
    let give_up = &layer.give_up;
    numbers.push(("give_up.after_seconds".into(), limit(give_up.after_seconds)));
    numbers.push(("give_up.beyond_home".into(), limit(give_up.beyond_home)));
    numbers.push(("give_up.rest_seconds".into(), give_up.rest_seconds));
    if let Some(LostSight::Search { seconds, radius }) = layer.lost_sight {
        numbers.push(("lost_sight.seconds".into(), Some(seconds)));
        numbers.push(("lost_sight.radius".into(), Some(radius)));
    }
    for (name, pool) in &layer.pools {
        numbers.push((format!("pools.{name}.hold_seconds"), pool.hold_seconds));
    }
    for (name, action) in &layer.actions {
        let fields = [
            ("min_range", action.min_range),
            ("max_range", action.max_range),
            ("weight", action.weight),
            ("cooldown", action.cooldown),
        ];
        numbers.extend(fields.map(|(field, n)| (format!("actions.{name}.{field}"), n)));
    }
    let mut wrong: Vec<ProfileProblem> = numbers
        .into_iter()
        .filter_map(|(at, n)| Some((at, n?)))
        .filter(|(_, n)| !(n.is_finite() && *n >= 0.0))
        .map(|(at, n)| ProfileProblem::new(at, format!("{n} must be 0 or more")))
        .collect();
    for (at, times) in [
        ("moves.reaction", moves.reaction),
        ("calls.delay", calls.delay),
    ] {
        if let Some((least, most)) = times
            && !(least >= 0.0 && most >= least && most.is_finite())
        {
            let problem = format!(
                "({least}, {most}) must be the shortest time, then the longest, in seconds"
            );
            wrong.push(ProfileProblem::new(at, problem));
        }
    }
    wrong
}

/// What doesn't fit together in resolved settings.
fn check_layers(
    settings: &Settings,
    brain: &impl Fn(&str) -> Result<BehaviorTree, String>,
) -> Vec<ProfileProblem> {
    let mut problems = check_actions(settings);
    match brain(settings.brain.as_deref().unwrap_or_default()) {
        Ok(tree) => problems.extend(check_brain(settings, &tree)),
        Err(reason) => problems.push(ProfileProblem::new("brain", reason)),
    }
    problems
}

fn check_actions(settings: &Settings) -> Vec<ProfileProblem> {
    let sight = settings.senses.filled().sight_range;
    let mut problems = Vec::new();
    for (name, layer) in &settings.actions {
        let action = layer.filled();
        let (min, max) = (action.min_range, action.max_range);
        let at = format!("actions.{name}");
        if min > max {
            let problem = format!("its shortest range ({min} m) is past its longest ({max} m)");
            problems.push(ProfileProblem::new(at, problem));
        } else if max > sight {
            let problem = format!("it reaches {max} m, but the actor sees only {sight} m");
            problems.push(ProfileProblem::new(at, problem));
        }
    }
    problems
}

/// What the settings name that `tree` doesn't, and the other way round.
fn check_brain(settings: &Settings, tree: &BehaviorTree) -> Vec<ProfileProblem> {
    let mut problems = Vec::new();
    for (key, value) in &settings.keys {
        let problem = match (tree.keys.get(key), value.ty()) {
            (None, _) => "the brain declares no such key".to_owned(),
            (Some(want), Some(got)) if *want != got => {
                format!("the brain's key is a {want:?}, not a {got:?}")
            }
            _ => continue,
        };
        problems.push(ProfileProblem::new(format!("keys.{key}"), problem));
    }
    for name in settings.interests.keys() {
        let whom = tree.keys.get(name) == Some(&BbType::Entity);
        let place = tree.keys.get(&format!("{name}_position")) == Some(&BbType::Vec3);
        if !whom && !place {
            let problem = format!(
                "the brain declares neither `{name}` (Entity) nor `{name}_position` (Vec3), so it never learns of it"
            );
            problems.push(ProfileProblem::new(format!("interests.{name}"), problem));
        }
    }
    let chooses = |kind: &NodeKind| matches!(kind, NodeKind::Task(TaskKind::UseAction { .. }));
    if settings.actions.is_empty() && tree.nodes.iter().any(|n| chooses(&n.kind)) {
        let problem = "the brain chooses among the profile's actions, but it lists none";
        problems.push(ProfileProblem::new("actions", problem));
    }
    let mut asked = BTreeSet::new();
    for node in &tree.nodes {
        if let NodeKind::Task(TaskKind::Act { action, .. }) = &node.kind {
            asked.insert(action);
        }
    }
    // A brain may also act without a list: the game then knows its actions.
    if !settings.actions.is_empty() {
        for action in asked {
            if !settings.actions.contains_key(action) {
                let problem = "the brain asks for this action, but the profile doesn't list it";
                problems.push(ProfileProblem::new(format!("actions.{action}"), problem));
            }
        }
    }
    problems
}

/// Entries a variant means to change, though the profile has none of that name.
fn strangers(base: &Settings, variant: &Settings) -> Vec<ProfileProblem> {
    let problem = "the profile has nothing of this name to change; is it misspelt?";
    let actions = variant.actions.iter().filter(|(name, action)| {
        !base.actions.contains_key(*name)
            && (action.enabled == Some(false) || action.max_range.is_none())
    });
    let interests = variant.interests.iter().filter(|(name, interest)| {
        !base.interests.contains_key(*name) && interest.notices.is_none()
    });
    let actions = actions.map(|(name, _)| format!("actions.{name}"));
    let interests = interests.map(|(name, _)| format!("interests.{name}"));
    actions
        .chain(interests)
        .map(|at| ProfileProblem::new(at, problem))
        .collect()
}
