//! Reads brains, position queries, scoring graphs and behavior profiles from a project: when play
//! starts, and in development also when a profile's file changes during play.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use concordia_api::{Engine, WorldSel};
use concordia_graph::{Diagnostic, NodeLibrary};
use concordia_terra::World;

use crate::engine::Trees;
use crate::profile::PROFILE_FORMAT;
use crate::scorer::Scorer;
use crate::{BbType, BehaviorTree, NodeKind, PositionQuery, Profile, Profiles, Queries, TaskKind};

/// How often the files of profiles in play are looked at.
const LOOK_EVERY: Duration = Duration::from_millis(250);

/// A profile's file extension.
pub(crate) const PROFILE_EXTENSION: &str = ".profile.ron";

/// Everything the AI reads from files.
#[derive(Debug, Clone, Default)]
pub(crate) struct Loaded {
    pub(crate) trees: BTreeMap<String, BehaviorTree>,
    failed: BTreeMap<String, String>,
    scorers: BTreeMap<String, Scorer>,
    queries: Queries,
    profiles: BTreeMap<String, Result<Profile, String>>,
    revision: u64,
}

impl Loaded {
    /// Loads the brain or profile at `path`, with all it needs, unless it is here. A failure is
    /// logged and kept.
    pub(crate) fn add(&mut self, engine: &Engine, path: &str) {
        if path.ends_with(PROFILE_EXTENSION) {
            if !self.profiles.contains_key(path) {
                let profile = load_profile(engine, path);
                self.add_profile(engine, path, profile);
            }
        } else if !self.trees.contains_key(path) && !self.failed.contains_key(path) {
            self.add_tree(engine, path);
        }
    }

    fn add_profile(&mut self, engine: &Engine, path: &str, profile: Result<Profile, String>) {
        match &profile {
            Ok(profile) => {
                for brain in profile.brains() {
                    self.add(engine, brain);
                }
            }
            Err(reason) => {
                tracing::warn!(target: "concordia::ai", profile = %path, %reason, "behavior profile not loaded");
            }
        }
        self.profiles.insert(path.to_owned(), profile);
    }

    fn add_tree(&mut self, engine: &Engine, path: &str) {
        let loaded = load_tree(engine, path)
            .and_then(|tree| load_scorers(engine, &tree, &mut self.scorers).map(|()| tree));
        match loaded {
            Ok(tree) => {
                self.trees.insert(path.to_owned(), tree);
            }
            Err(reason) => {
                tracing::warn!(target: "concordia::ai", tree = %path, %reason, "behavior tree not loaded");
                self.failed.insert(path.to_owned(), reason);
            }
        }
    }

    /// Loads the position queries its brains name.
    pub(crate) fn add_queries(&mut self, engine: &Engine) {
        self.queries = load_queries(engine, &self.trees);
    }

    /// Makes it what `world` plays with.
    pub(crate) fn put_in(self, world: &mut World) {
        let mut profiles = Profiles::new(self.profiles);
        profiles.revision = self.revision;
        world.insert_resource(profiles);
        world.insert_resource(self.queries);
        let trees = Trees::with_failures(self.trees, self.failed).with_scorers(self.scorers);
        let before = world.resource::<Trees>().cloned();
        world.insert_resource(match before {
            Some(before) => trees.after(&before),
            None => trees,
        });
    }
}

/// Files read again, waiting for the play world to take them between two ticks.
#[derive(Debug, Default)]
pub(crate) struct Inbox(Mutex<Option<Loaded>>);

impl Inbox {
    /// Takes what waits.
    pub(crate) fn take(&self) -> Option<Loaded> {
        locked(&self.0).take()
    }
}

/// Follows the files of the profiles in play.
#[derive(Debug, Default)]
pub(crate) struct LiveEdits(Mutex<Watched>);

#[derive(Debug, Default)]
struct Watched {
    loaded: Loaded,
    stamps: BTreeMap<String, Option<Stamp>>,
    inbox: Arc<Inbox>,
    looked: Option<Instant>,
}

/// When a file was written, and how long it is.
type Stamp = (SystemTime, u64);

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn stamp(engine: &Engine, path: &str) -> Option<Stamp> {
    let file = engine.project_file(path, PROFILE_EXTENSION).ok()?;
    let about = std::fs::metadata(file).ok()?;
    Some((about.modified().ok()?, about.len()))
}

impl LiveEdits {
    /// Follows `loaded` in a new play world, which takes changes from the returned inbox.
    pub(crate) fn start(&self, engine: &Engine, loaded: &Loaded) -> Arc<Inbox> {
        let mut watched = locked(&self.0);
        let paths = loaded.profiles.keys();
        *watched = Watched {
            stamps: paths.map(|p| (p.clone(), stamp(engine, p))).collect(),
            loaded: loaded.clone(),
            ..Watched::default()
        };
        Arc::clone(&watched.inbox)
    }

    /// Hands the brain at `path` as its file is now to the actors in play, between two ticks.
    pub(crate) fn apply(&self, engine: &Engine, path: &str) -> Result<(), String> {
        let checked = check_brain(engine, path)?;
        let mut watched = locked(&self.0);
        let Watched { loaded, inbox, .. } = &mut *watched;
        loaded.failed.remove(path);
        loaded.trees.insert(path.to_owned(), checked.tree);
        loaded.scorers.extend(checked.scorers);
        loaded.add_queries(engine);
        *locked(&inbox.0) = Some(loaded.clone());
        tracing::info!(target: "concordia::ai", tree = %path, "behavior tree applied during play");
        Ok(())
    }

    /// Whether the brain at `path` in play does what `tree` does (`None`: it isn't in play).
    pub(crate) fn plays(&self, path: &str, tree: Option<&BehaviorTree>) -> Option<bool> {
        let watched = locked(&self.0);
        if let Some(playing) = watched.loaded.trees.get(path) {
            return Some(tree.is_some_and(|tree| same_brain(playing, tree)));
        }
        watched.loaded.failed.contains_key(path).then_some(false)
    }

    /// Reads changed profiles again. One with a mistake is logged and stays as it was.
    pub(crate) fn poll(&self, engine: &Engine) {
        let mut watched = locked(&self.0);
        let recent = watched.looked.is_some_and(|t| t.elapsed() < LOOK_EVERY);
        if recent || watched.stamps.is_empty() || engine.world(WorldSel::play).is_err() {
            return;
        }
        // A recording holds no file edits: they wait until it ends (ADR-0304).
        if engine.recording().is_some() {
            return;
        }
        watched.looked = Some(Instant::now());
        let Watched {
            loaded,
            stamps,
            inbox,
            ..
        } = &mut *watched;
        let mut changed = false;
        for (path, seen) in stamps {
            let now = stamp(engine, path);
            if now == *seen || now.is_none() {
                continue;
            }
            *seen = now;
            match load_profile(engine, path) {
                Ok(profile) => {
                    loaded.add_profile(engine, path, Ok(profile));
                    changed = true;
                    tracing::info!(target: "concordia::ai", profile = %path, "behavior profile read again");
                }
                Err(reason) => {
                    tracing::warn!(target: "concordia::ai", profile = %path, %reason, "the edited profile has a mistake; actors keep their settings");
                }
            }
        }
        if changed {
            loaded.add_queries(engine);
            loaded.revision += 1;
            *locked(&inbox.0) = Some(loaded.clone());
        }
    }
}

/// A brain read from its file, with all it needs.
struct Checked {
    tree: BehaviorTree,
    scorers: BTreeMap<String, Scorer>,
}

/// Reads the brain at `path` and everything it names; the first mistake refuses it.
fn check_brain(engine: &Engine, path: &str) -> Result<Checked, String> {
    let tree = load_tree(engine, path)?;
    let mut scorers = BTreeMap::new();
    load_scorers(engine, &tree, &mut scorers)?;
    for node in &tree.nodes {
        if let NodeKind::Task(TaskKind::FindPosition { query, .. }) = &node.kind {
            load_query(engine, query)?;
        }
    }
    Ok(Checked { tree, scorers })
}

/// Whether actors in play can take the brain at `path`: its first mistake if not.
pub(crate) fn brain_problem(engine: &Engine, path: &str) -> Option<String> {
    check_brain(engine, path).err()
}

/// Whether two trees do the same: names don't count.
fn same_brain(a: &BehaviorTree, b: &BehaviorTree) -> bool {
    let same = |(a, b): (&crate::BtNode, &crate::BtNode)| a.kind == b.kind && a.end == b.end;
    a.keys == b.keys && a.nodes.len() == b.nodes.len() && a.nodes.iter().zip(&b.nodes).all(same)
}

/// Reads and checks the profile at `path`.
pub(crate) fn load_profile(engine: &Engine, path: &str) -> Result<Profile, String> {
    let file = engine
        .project_file(path, PROFILE_EXTENSION)
        .map_err(|e| e.message)?;
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{path}: {e}"))?;
    let profile: Profile =
        concordia_scene::read_document(&text).map_err(|e| format!("{path}: {e}"))?;
    if profile.format != PROFILE_FORMAT {
        let format = profile.format;
        return Err(format!(
            "{path}: format {format} is unknown; this engine reads {PROFILE_FORMAT}"
        ));
    }
    let wrong = crate::profile_check::impossible(&profile);
    match wrong.first() {
        Some(problem) => Err(format!("{path}: {}: {}", problem.at, problem.problem)),
        None => Ok(profile),
    }
}

/// Loads every position query `trees` name; a query that fails, or that reads a key its tree
/// doesn't declare, is logged.
pub(crate) fn load_queries(engine: &Engine, trees: &BTreeMap<String, BehaviorTree>) -> Queries {
    let mut queries: BTreeMap<String, Result<PositionQuery, String>> = BTreeMap::new();
    for (tree_path, tree) in trees {
        for node in &tree.nodes {
            let NodeKind::Task(TaskKind::FindPosition { query: path, .. }) = &node.kind else {
                continue;
            };
            let query = queries.entry(path.clone()).or_insert_with(|| {
                load_query(engine, path).inspect_err(|reason| {
                    tracing::warn!(target: "concordia::ai", query = %path, %reason, "position query not loaded");
                })
            });
            let unknown = query
                .iter()
                .flat_map(|q| q.keys())
                .find(|key| !matches!(tree.keys.get(*key), Some(BbType::Entity | BbType::Vec3)));
            if let Some(key) = unknown {
                tracing::warn!(target: "concordia::ai", query = %path, tree = %tree_path, key, "the query reads a key the tree doesn't declare as an Entity or Vec3; it will always fail");
            }
        }
    }
    Queries::new(queries)
}

/// Reads and checks a `.query.ron`.
pub(crate) fn load_query(engine: &Engine, path: &str) -> Result<PositionQuery, String> {
    let file = engine
        .project_file(path, ".query.ron")
        .map_err(|e| e.message)?;
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{path}: {e}"))?;
    let query: PositionQuery =
        concordia_scene::read_document(&text).map_err(|e| format!("{path}: {e}"))?;
    query.validate().map_err(|e| format!("{path}: {e}"))?;
    Ok(query)
}

/// Reads and checks a tree: a `.bt.ron`, or a Behavior `.graph.ron` compiled to one.
pub(crate) fn load_tree(engine: &Engine, path: &str) -> Result<BehaviorTree, String> {
    if path.ends_with(".graph.ron") {
        return load_graph_tree(engine, path);
    }
    let file = engine
        .project_file(path, ".bt.ron")
        .map_err(|e| e.message)?;
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{path}: {e}"))?;
    let tree: BehaviorTree =
        concordia_scene::read_document(&text).map_err(|e| format!("{path}: {e}"))?;
    tree.validate().map_err(|e| format!("{path}: {e}"))?;
    Ok(tree)
}

/// Reads a Behavior graph and compiles it to a tree.
pub(crate) fn load_graph_tree(engine: &Engine, path: &str) -> Result<BehaviorTree, String> {
    let graph = load_graph(engine, path)?;
    crate::compile_behavior(&graph, &NodeLibrary::core())
        .map_err(|d| format!("{path}: {}", lines(&d)))
}

/// Reads a `.graph.ron`.
pub(crate) fn load_graph(engine: &Engine, path: &str) -> Result<concordia_graph::Graph, String> {
    let file = engine
        .project_file(path, ".graph.ron")
        .map_err(|e| e.message)?;
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{path}: {e}"))?;
    concordia_graph::read_graph(&text).map_err(|e| format!("{path}: {e}"))
}

/// Compiles the Function graphs `tree` scores with, and checks that its keys fill their inputs.
pub(crate) fn load_scorers(
    engine: &Engine,
    tree: &BehaviorTree,
    scorers: &mut BTreeMap<String, Scorer>,
) -> Result<(), String> {
    let options = tree.nodes.iter().filter_map(|n| match &n.kind {
        NodeKind::UtilitySelector { options, .. } => Some(options),
        _ => None,
    });
    for path in options.flatten().flat_map(|o| o.graphs()) {
        if !scorers.contains_key(path) {
            let graph = load_graph(engine, path)?;
            let scorer = Scorer::new(&graph, &NodeLibrary::core());
            scorers.insert(path.to_owned(), scorer.map_err(|e| format!("{path}: {e}"))?);
        }
        let fits = scorers[path].fits(&tree.keys);
        fits.map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(())
}

/// Diagnostics as one line of text.
pub(crate) fn lines(diagnostics: &[Diagnostic]) -> String {
    let lines: Vec<String> = diagnostics
        .iter()
        .map(|d| format!("{:?} at {:?}/{:?}: {}", d.code, d.node_id, d.pin, d.message))
        .collect();
    lines.join("; ")
}
