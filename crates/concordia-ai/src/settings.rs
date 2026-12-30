//! The settings of a behavior profile (M23a 23a.6, ADR-0303). Every one is optional, so layers of
//! them stack: a layer changes only what it names. `Parts` are the components they fill.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::{
    BbValue, Brain, Calls, Faction, Interest, Interests, Moves, Notice, Perceiver, Pick, TurnOrder,
    TurnPool, TurnPools,
};

/// What an actor does when it loses sight of whom it follows.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.LostSight")]
pub enum LostSight {
    /// Go to where it last sensed them, and stop when its memory fades.
    #[default]
    GoToLastSeen,
    /// Stop at once.
    Stop,
    /// Go there, then look around.
    Search {
        /// Seconds it searches.
        seconds: f32,
        /// Metres around the place it searches.
        radius: f32,
    },
}

/// A limit that may be off.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Limit")]
pub enum Limit {
    /// No limit.
    #[default]
    Never,
    /// At this value.
    At(f32),
}

/// How an actor follows, from its profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Following", category = "AI", default)]
#[serde(default, deny_unknown_fields)]
pub struct Following {
    /// What it does when it loses sight of whom it follows.
    pub lost_sight: LostSight,
    /// Seconds before it gives up a chase.
    pub after_seconds: Limit,
    /// Metres from home at which it gives up a chase.
    pub beyond_home: Limit,
    /// Seconds it then leaves its target alone, unless the target hurts it.
    pub rest_seconds: f32,
}

impl Default for Following {
    fn default() -> Self {
        Self {
            lost_sight: LostSight::default(),
            after_seconds: Limit::default(),
            beyond_home: Limit::default(),
            rest_seconds: 5.0,
        }
    }
}

/// The turn an action needs.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.ActionTurn")]
#[serde(deny_unknown_fields)]
pub struct ActionTurn {
    /// The target's pool.
    pub pool: String,
    /// What it costs.
    pub cost: u32,
}

/// Something an actor can do: only the game knows what it means.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Action")]
#[serde(default, deny_unknown_fields)]
pub struct Action {
    /// Metres to its target, at least.
    pub min_range: f32,
    /// Metres to its target, at most.
    pub max_range: f32,
    /// How often it is chosen, against the others possible.
    pub weight: f32,
    /// Seconds after it ends before it is possible again.
    pub cooldown: f32,
    /// The turn it needs (none: no turn).
    pub turn: Option<ActionTurn>,
    /// Off: never chosen.
    pub enabled: bool,
}

impl Default for Action {
    fn default() -> Self {
        Self {
            min_range: 0.0,
            max_range: 2.0,
            weight: 1.0,
            cooldown: 0.0,
            turn: None,
            enabled: true,
        }
    }
}

/// What an actor can do, by name.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Actions", category = "AI", default)]
#[serde(default, deny_unknown_fields)]
pub struct Actions {
    /// The actions.
    pub by_name: BTreeMap<String, Action>,
}

/// A layer over a `T`: the fields it names, and no others.
pub(crate) trait Layer: Clone + PartialEq + Default {
    /// What it changes.
    type Of: Clone + PartialEq + Default;
    /// Puts `top` over this one.
    fn put_over(&mut self, top: &Self);
    /// Writes the fields it names.
    fn fill(&self, into: &mut Self::Of);
    /// The fields of `now` that differ from `was`.
    fn changed(now: &Self::Of, was: &Self::Of) -> Self;

    /// Whether it names nothing.
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The engine's defaults with this over them.
    fn filled(&self) -> Self::Of {
        let mut of = Self::Of::default();
        self.fill(&mut of);
        of
    }
}

macro_rules! layer {
    ($(#[$meta:meta])* $name:ident of $of:ident { $($(#[$field_meta:meta])* $field:ident: $ty:ty,)* }) => {
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
        #[serde(default, deny_unknown_fields)]
        $(#[$meta])*
        pub struct $name {
            $($(#[$field_meta])* #[serde(skip_serializing_if = "Option::is_none")] pub $field: Option<$ty>,)*
        }

        impl Layer for $name {
            type Of = $of;

            fn put_over(&mut self, top: &Self) {
                $(if top.$field.is_some() {
                    self.$field.clone_from(&top.$field);
                })*
            }

            fn fill(&self, into: &mut $of) {
                $(if let Some(value) = &self.$field {
                    into.$field.clone_from(value);
                })*
            }

            fn changed(now: &$of, was: &$of) -> Self {
                Self {
                    $($field: (now.$field != was.$field).then(|| now.$field.clone()),)*
                }
            }
        }
    };
}

layer! {
    /// Changes to `ai.Moves`.
    #[reflect(name = "ai.MovesSettings")]
    MovesSettings of Moves {
        /// Metres a second when walking.
        walk: f32,
        /// Metres a second when running.
        run: f32,
        /// Degrees it turns in a second.
        turn: f32,
        /// Whether it faces where it walks.
        face_travel: bool,
        /// Whether it notices an `ai.Danger` it stands in.
        can_dodge: bool,
        /// The shortest and longest time it takes to notice one, in seconds.
        reaction: (f32, f32),
    }
}

layer! {
    /// Changes to `ai.Perceiver`.
    #[reflect(name = "ai.SensesSettings")]
    SensesSettings of Perceiver {
        /// Metres it sees.
        sight_range: f32,
        /// Degrees of its view cone.
        sight_fov: f32,
        /// Metres it hears.
        hearing_range: f32,
        /// Seconds a full-strength memory lasts.
        memory_seconds: f32,
        /// Height of its eyes.
        eye_height: f32,
        /// Sides it takes for hostile (empty: every side but its own).
        notices: Vec<String>,
    }
}

layer! {
    /// Changes to an interest.
    #[reflect(name = "ai.InterestSettings")]
    InterestSettings of Interest {
        /// Whom it notices.
        notices: Notice,
        /// Whom it chooses.
        pick: Pick,
        /// Off: it notices nobody.
        enabled: bool,
    }
}

layer! {
    /// Changes to how an actor calls and answers, but for its topics.
    #[reflect(name = "ai.CallsSettings")]
    CallsSettings of Calls {
        /// Metres its calls carry.
        range: f32,
        /// The topics it answers.
        answers: BTreeMap<String, bool>,
        /// The shortest and longest delay before it answers, in seconds.
        delay: (f32, f32),
        /// Whether it calls out what it answers.
        pass_on: bool,
        /// Whether answering puts it in the caller's group.
        join: bool,
    }
}

layer! {
    /// Changes to a turn pool.
    #[reflect(name = "ai.PoolSettings")]
    PoolSettings of TurnPool {
        /// The most that turns held at once may cost together.
        limit: u32,
        /// Who goes first.
        order: TurnOrder,
        /// Seconds before a held turn is taken back (0: never).
        hold_seconds: f32,
    }
}

layer! {
    /// Changes to when an actor gives up a chase.
    #[reflect(name = "ai.GiveUpSettings")]
    GiveUpSettings of Following {
        /// Seconds before it gives up.
        after_seconds: Limit,
        /// Metres from home at which it gives up.
        beyond_home: Limit,
        /// Seconds it then leaves its target alone, unless the target hurts it.
        rest_seconds: f32,
    }
}

layer! {
    /// Changes to an action.
    #[reflect(name = "ai.ActionSettings")]
    ActionSettings of Action {
        /// Metres to its target, at least.
        min_range: f32,
        /// Metres to its target, at most.
        max_range: f32,
        /// How often it is chosen, against the others possible.
        weight: f32,
        /// Seconds after it ends before it is possible again.
        cooldown: f32,
        /// The turn it needs.
        turn: Option<ActionTurn>,
        /// Off: never chosen.
        enabled: bool,
    }
}

/// One layer of a profile: only what it names changes.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Settings")]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Another brain than the profile's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brain: Option<String>,
    /// Its side (`ai.Faction`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    /// How it moves (`ai.Moves`).
    #[serde(skip_serializing_if = "Layer::is_empty")]
    pub moves: MovesSettings,
    /// What it senses with (`ai.Perceiver`).
    #[serde(skip_serializing_if = "Layer::is_empty")]
    pub senses: SensesSettings,
    /// What it tracks, by name (`ai.Interests`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub interests: BTreeMap<String, InterestSettings>,
    /// What it does when it loses sight of whom it follows (`ai.Following`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lost_sight: Option<LostSight>,
    /// When it gives up a chase (`ai.Following`).
    #[serde(skip_serializing_if = "Layer::is_empty")]
    pub give_up: GiveUpSettings,
    /// How it calls and answers (`ai.Calls`).
    #[serde(skip_serializing_if = "Layer::is_empty")]
    pub calls: CallsSettings,
    /// The turns others may take with it, by pool (`ai.TurnPools`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pools: BTreeMap<String, PoolSettings>,
    /// Blackboard values its brain starts with.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, BbValue>,
    /// What it can do, by name (`ai.Actions`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub actions: BTreeMap<String, ActionSettings>,
}

impl Settings {
    /// Puts `top` over this layer.
    pub fn put_over(&mut self, top: &Self) {
        if top.brain.is_some() {
            self.brain.clone_from(&top.brain);
        }
        if top.side.is_some() {
            self.side.clone_from(&top.side);
        }
        if top.lost_sight.is_some() {
            self.lost_sight = top.lost_sight;
        }
        self.moves.put_over(&top.moves);
        self.senses.put_over(&top.senses);
        self.give_up.put_over(&top.give_up);
        let mut answers = self.calls.answers.take().unwrap_or_default();
        answers.extend(top.calls.answers.clone().unwrap_or_default());
        self.calls.put_over(&top.calls);
        self.calls.answers = (!answers.is_empty()).then_some(answers);
        put_over_each(&mut self.interests, &top.interests);
        put_over_each(&mut self.pools, &top.pools);
        put_over_each(&mut self.actions, &top.actions);
        self.keys.extend(top.keys.clone());
    }

    /// The components these settings name, over the engine's defaults.
    pub(crate) fn parts(&self) -> Parts {
        let follows = self.lost_sight.is_some() || !self.give_up.is_empty();
        let senses = !self.senses.is_empty() || !self.interests.is_empty();
        Parts {
            brain: self.brain.clone().map(|tree| Brain { tree }),
            faction: self.side.clone().map(|name| Faction { name }),
            moves: (!self.moves.is_empty()).then(|| self.moves.filled()),
            perceiver: senses.then(|| self.senses.filled()),
            interests: (!self.interests.is_empty()).then(|| Interests {
                by_name: filled_each(&self.interests),
            }),
            following: follows.then(|| Following {
                lost_sight: self.lost_sight.unwrap_or_default(),
                ..self.give_up.filled()
            }),
            calls: (!self.calls.is_empty()).then(|| self.calls.filled()),
            pools: (!self.pools.is_empty()).then(|| TurnPools {
                pools: filled_each(&self.pools),
            }),
            actions: (!self.actions.is_empty()).then(|| Actions {
                by_name: filled_each(&self.actions),
            }),
        }
    }

    /// What someone changed on an actor's components since they were `was`.
    pub(crate) fn edits(now: &Parts, was: &Parts) -> Self {
        let was = was.clone().or_default();
        let mut edits = Self::default();
        if let Some(brain) = &now.brain {
            edits.brain = (brain.tree != was.brain.tree).then(|| brain.tree.clone());
        }
        if let Some(side) = &now.faction {
            edits.side = (side.name != was.faction.name).then(|| side.name.clone());
        }
        if let Some(moves) = &now.moves {
            edits.moves = Layer::changed(moves, &was.moves);
        }
        if let Some(senses) = &now.perceiver {
            edits.senses = Layer::changed(senses, &was.perceiver);
        }
        if let Some(following) = &now.following {
            edits.give_up = Layer::changed(following, &was.following);
            edits.lost_sight =
                (following.lost_sight != was.following.lost_sight).then_some(following.lost_sight);
        }
        if let Some(calls) = &now.calls {
            edits.calls = Layer::changed(calls, &was.calls);
            edits.calls.answers = changed_answers(&calls.answers, &was.calls.answers);
        }
        if let Some(interests) = &now.interests {
            let off = InterestSettings {
                enabled: Some(false),
                ..InterestSettings::default()
            };
            edits.interests = changed_each(&interests.by_name, &was.interests.by_name, Some(off));
        }
        if let Some(pools) = &now.pools {
            edits.pools = changed_each(&pools.pools, &was.pools.pools, None);
        }
        if let Some(actions) = &now.actions {
            let off = ActionSettings {
                enabled: Some(false),
                ..ActionSettings::default()
            };
            edits.actions = changed_each(&actions.by_name, &was.actions.by_name, Some(off));
        }
        edits
    }
}

/// The topics whose answer changed; one taken out is answered no more.
fn changed_answers(
    now: &BTreeMap<String, bool>,
    was: &BTreeMap<String, bool>,
) -> Option<BTreeMap<String, bool>> {
    let mut changed: BTreeMap<String, bool> = now
        .iter()
        .filter(|(topic, answers)| was.get(*topic) != Some(answers))
        .map(|(topic, answers)| (topic.clone(), *answers))
        .collect();
    let gone = was.keys().filter(|topic| !now.contains_key(*topic));
    changed.extend(gone.map(|topic| (topic.clone(), false)));
    (!changed.is_empty()).then_some(changed)
}

fn put_over_each<L: Layer>(under: &mut BTreeMap<String, L>, top: &BTreeMap<String, L>) {
    for (name, layer) in top {
        under.entry(name.clone()).or_default().put_over(layer);
    }
}

fn filled_each<L: Layer>(layers: &BTreeMap<String, L>) -> BTreeMap<String, L::Of> {
    layers
        .iter()
        .map(|(name, layer)| (name.clone(), layer.filled()))
        .collect()
}

/// The entries that changed or are new; one taken out becomes `off`, if there is such a thing.
fn changed_each<L: Layer>(
    now: &BTreeMap<String, L::Of>,
    was: &BTreeMap<String, L::Of>,
    off: Option<L>,
) -> BTreeMap<String, L> {
    let mut changed = BTreeMap::new();
    for (name, of) in now {
        let before = was.get(name);
        let layer = L::changed(of, &before.cloned().unwrap_or_default());
        if before.is_none() || !layer.is_empty() {
            changed.insert(name.clone(), layer);
        }
    }
    if let Some(off) = off {
        for name in was.keys().filter(|name| !now.contains_key(*name)) {
            changed.insert(name.clone(), off.clone());
        }
    }
    changed
}

macro_rules! parts {
    ($($field:ident: $ty:ident,)*) => {
        /// The components a profile fills.
        #[derive(Debug, Clone, PartialEq, Default)]
        pub(crate) struct Parts {
            $(pub(crate) $field: Option<$ty>,)*
        }

        /// `Parts`, with the engine's defaults for the absent.
        struct WholeParts {
            $($field: $ty,)*
        }

        impl Parts {
            fn or_default(self) -> WholeParts {
                WholeParts { $($field: self.$field.unwrap_or_default(),)* }
            }

            /// Copies the components entity `id` has.
            pub(crate) fn of(
                view: &mut concordia_terra::View<'_>,
                id: concordia_core::id::EntityId,
            ) -> Self {
                let mut parts = Self::default();
                $(if let Ok(q) = view.query::<&$ty>() {
                    q.for_each_of(&[id], |_, c| parts.$field = Some(c.clone()));
                })*
                parts
            }

            /// Makes entity `id`'s components, now `now`, these. One these lack is taken off if
            /// the last profile (`was`) gave it.
            pub(crate) fn put_on(
                self,
                commands: &mut concordia_terra::CommandBuffer,
                id: concordia_core::id::EntityId,
                now: &Self,
                was: &Self,
            ) {
                $(match self.$field {
                    Some(new) if now.$field.as_ref() != Some(&new) => commands.insert(id, new),
                    None if was.$field.is_some() && now.$field.is_some() => {
                        commands.remove::<$ty>(id);
                    }
                    _ => {}
                })*
            }
        }

        /// Declares that a processor reads them.
        macro_rules! reads_parts {
            ($processor:expr) => { $processor$(.reads::<crate::$ty>())* };
        }
        pub(crate) use reads_parts;
    };
}

parts! {
    brain: Brain,
    faction: Faction,
    moves: Moves,
    perceiver: Perceiver,
    interests: Interests,
    following: Following,
    calls: Calls,
    pools: TurnPools,
    actions: Actions,
}
