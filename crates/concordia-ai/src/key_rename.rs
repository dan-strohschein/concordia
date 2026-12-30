//! `ai.key_rename` (M23b 23b.3, ADR-0304 E9): renames something a brain remembers in every file
//! that uses it, as one undo step.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method, TextFile};
use concordia_command::Actor;
use concordia_graph::{Graph, Input, Literal};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::group::GROUP_PREFIX;
use crate::loading::{PROFILE_EXTENSION, load_graph, load_query, load_tree};
use crate::settings::Settings;
use crate::{BehaviorTree, HOME, IN_DANGER, NodeKind, PositionQuery, Profile, TaskKind};

const GRAPH: &str = ".graph.ron";
const TREE: &str = ".bt.ron";
const QUERY: &str = ".query.ron";
/// Where an interest keeps the place of what it found.
const POSITION: &str = "_position";
/// The keys the engine writes itself.
const ENGINE_KEYS: [&str; 7] = [
    HOME,
    IN_DANGER,
    "call",
    "call_from",
    "call_position",
    "call_about",
    "call_about_position",
];
/// The node settings that name a key, in trees and graphs alike.
const KEY_FIELDS: [&str; 6] = [
    "key",
    "target_key",
    "about_key",
    "route_key",
    "around_key",
    "around",
];
/// Files that may name a key as text and are listed, never edited.
const MENTIONS: [&str; 4] = [".rs", ".scene.ron", ".cs", ".cpp"];
/// The most mentions listed.
const MOST_MENTIONS: usize = 200;

/// Rename a blackboard key of a brain in every file that uses it: the brain, the profiles and
/// their variants, the scoring graphs and position queries, and any other brain that shares one
/// of those. One undo step. An interest's `<name>` and `<name>_position` are renamed together.
/// Scripts and scenes that name the key are listed, not changed. Keys the engine fills
/// (`call`, `in_danger`, `home`) and a group's (`group.`) can't be renamed. Actors in play take
/// the new brain with `ai.apply`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiKeyRename;

/// Parameters of `ai.key_rename`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AiKeyRenameParams {
    /// The brain (`ai/guard.graph.ron` or `ai/guard.bt.ron`).
    pub path: String,
    /// The key's name now.
    pub from: String,
    /// Its new name.
    pub to: String,
    /// Only say what would change (default false).
    pub preview: Option<bool>,
    /// Who is editing (default: the session's actor).
    pub actor: Option<Actor>,
}

/// A line that names the key and isn't changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.KeyMention")]
pub struct KeyMention {
    /// The file.
    pub path: String,
    /// The line (from 1).
    pub line: u32,
    /// What it says.
    pub text: String,
}

/// Result of `ai.key_rename`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiKeyRenameResult {
    /// Each key renamed, `[from, to]`.
    pub renamed: Vec<(String, String)>,
    /// The files changed (or that would be).
    pub files: Vec<String>,
    /// Scripts and scenes that may need the same change by hand.
    pub mentions: Vec<KeyMention>,
}

impl Method for AiKeyRename {
    const NAME: &'static str = "ai.key_rename";
    const MUTATES: bool = true;
    type Params = AiKeyRenameParams;
    type Result = AiKeyRenameResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: AiKeyRenameParams,
    ) -> Result<AiKeyRenameResult, ApiError> {
        let to = p.to.trim();
        let invalid =
            |at: &str, why: String| ApiError::new(ApiErrorKind::InvalidParams, why).at(at);
        check_names(&p.from, to).map_err(|(at, why)| invalid(at, why))?;
        let project = Project::read(engine, &p.path).map_err(|why| invalid("/path", why))?;
        let names = project
            .pairs(&p.path, &p.from, to)
            .map_err(|why| invalid("/to", why))?;
        let texts = project
            .renamed(engine, &p.path, &names)
            .map_err(|why| invalid("/to", why))?;
        let result = AiKeyRenameResult {
            files: texts.iter().map(|file| file.path.clone()).collect(),
            mentions: mentions(engine.project(), &project.others, &names),
            renamed: names.into_iter().collect(),
        };
        if p.preview != Some(true) {
            engine.write_texts(ctx, Self::NAME, &texts)?;
        }
        Ok(result)
    }
}

/// Old names to new ones.
type Names = BTreeMap<String, String>;

/// Whether `from` may become `to`, as names go: the parameter at fault, and why.
fn check_names(from: &str, to: &str) -> Result<(), (&'static str, String)> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    if to.is_empty() || !to.chars().all(word) {
        return Err(("/to", "a key's name is letters, digits and _".into()));
    }
    if from == to {
        return Err(("/to", "that is its name already".into()));
    }
    for (at, name) in [("/from", from), ("/to", to)] {
        if ENGINE_KEYS.contains(&name) {
            return Err((
                at,
                format!("the engine fills `{name}` itself, by that name"),
            ));
        }
    }
    if from.starts_with(GROUP_PREFIX) {
        return Err((
            "/from",
            "a group's keys belong to the group, not to one brain".into(),
        ));
    }
    Ok(())
}

/// The project's behavior files.
struct Project {
    trees: BTreeMap<String, BehaviorTree>,
    profiles: BTreeMap<String, Profile>,
    /// Every other text file that may mention a key.
    others: Vec<String>,
}

impl Project {
    /// Reads every brain and profile; only a mistake in `brain` stops it.
    fn read(engine: &Engine, brain: &str) -> Result<Self, String> {
        let mut paths = Vec::new();
        walk(engine.project(), "", &mut paths);
        let mut trees = BTreeMap::from([(brain.to_owned(), load_tree(engine, brain)?)]);
        let mut profiles = BTreeMap::new();
        let mut others = Vec::new();
        for path in paths {
            if path.ends_with(PROFILE_EXTENSION) {
                let text = engine.read_text(&path, PROFILE_EXTENSION);
                if let Ok(Some(text)) = text
                    && let Ok(profile) = concordia_scene::read_document::<Profile>(&text)
                {
                    profiles.insert(path, profile);
                }
            } else if path.ends_with(TREE) || path.ends_with(GRAPH) {
                // Other kinds of graph aren't trees.
                if path != brain
                    && let Ok(tree) = load_tree(engine, &path)
                {
                    trees.insert(path, tree);
                }
            } else if MENTIONS.iter().any(|end| path.ends_with(end)) {
                others.push(path);
            }
        }
        Ok(Self {
            trees,
            profiles,
            others,
        })
    }

    /// The keys to rename: `from`, and its other half when a profile's interest fills both.
    fn pairs(&self, brain: &str, from: &str, to: &str) -> Result<Names, String> {
        let keys = &self.trees[brain].keys;
        if !keys.contains_key(from) {
            return Err(format!("{brain} has no key `{from}`"));
        }
        let users = self.profiles.values().filter(|p| brains(p).contains(brain));
        let interests: BTreeSet<&String> = users
            .flat_map(layers)
            .flat_map(|l| l.interests.keys())
            .collect();
        let half = |name: &str| format!("{name}{POSITION}");
        let base = from.strip_suffix(POSITION).map(str::to_owned);
        let mut names = Names::from([(from.to_owned(), to.to_owned())]);
        if interests.contains(&from.to_owned()) {
            names.insert(half(from), half(to));
        } else if let Some(base) = base.filter(|b| interests.contains(b)) {
            let Some(to) = to.strip_suffix(POSITION).filter(|t| !t.is_empty()) else {
                return Err(format!(
                    "the interest `{base}` fills this key, so its name ends in {POSITION}"
                ));
            };
            names.insert(base, to.to_owned());
        }
        Ok(names)
    }

    /// Each file that changes, as it will be: what `brain` is linked to by files that name
    /// one of `names`.
    fn renamed(
        &self,
        engine: &Engine,
        brain: &str,
        names: &Names,
    ) -> Result<Vec<TextFile>, String> {
        let mut found = BTreeSet::from([brain.to_owned()]);
        let mut shared = BTreeSet::new();
        loop {
            let before = found.len() + shared.len();
            for (path, profile) in &self.profiles {
                let uses = brains(profile);
                if !uses.is_disjoint(&found) && names_key(profile, names) {
                    shared.insert(path.clone());
                    found.extend(uses.into_iter().filter(|b| self.trees.contains_key(b)));
                }
            }
            for path in found.clone() {
                for part in parts(&self.trees[&path]) {
                    if names_part(engine, &part, names)? {
                        shared.insert(part);
                    }
                }
            }
            for (path, tree) in &self.trees {
                if parts(tree).iter().any(|part| shared.contains(part)) {
                    found.insert(path.clone());
                }
            }
            if found.len() + shared.len() == before {
                break;
            }
        }
        for path in &found {
            let keys = &self.trees[path].keys;
            let has = |name: &&String| keys.contains_key(*name);
            if let Some(taken) = names.values().find(has) {
                return Err(format!("{path} has a key `{taken}` already"));
            }
        }
        let mut texts = Vec::new();
        for path in found.into_iter().chain(shared) {
            let extension = [PROFILE_EXTENSION, TREE, QUERY, GRAPH]
                .into_iter()
                .find(|end| path.ends_with(end))
                .unwrap_or(GRAPH);
            let was = engine.read_text(&path, extension).map_err(|e| e.message)?;
            let was = was.ok_or_else(|| format!("{path} is gone"))?;
            let text = rewritten(&path, &was, names).map_err(|why| format!("{path}: {why}"))?;
            if text != was {
                texts.push(TextFile {
                    path,
                    extension: extension.to_owned(),
                    text,
                });
            }
        }
        Ok(texts)
    }
}

/// Every layer of a profile.
fn layers(profile: &Profile) -> impl Iterator<Item = &Settings> {
    std::iter::once(&profile.settings).chain(profile.variants.values())
}

/// The brains a profile gives, in any variant.
fn brains(profile: &Profile) -> BTreeSet<String> {
    let given = layers(profile).filter_map(|l| l.brain.clone());
    given.chain([profile.brain.clone()]).collect()
}

fn names_key(profile: &Profile, names: &Names) -> bool {
    layers(profile).any(|l| {
        let mut named = l.interests.keys().chain(l.keys.keys());
        named.any(|key| names.contains_key(key))
    })
}

/// The scoring graphs and position queries a tree uses.
fn parts(tree: &BehaviorTree) -> BTreeSet<String> {
    let of = |kind: &NodeKind| match kind {
        NodeKind::UtilitySelector { options, .. } => {
            let graphs = options.iter().flat_map(|o| o.graphs());
            graphs.map(str::to_owned).collect()
        }
        NodeKind::Task(TaskKind::FindPosition { query, .. }) => vec![query.clone()],
        _ => Vec::new(),
    };
    tree.nodes.iter().flat_map(|n| of(&n.kind)).collect()
}

/// Whether the scoring graph or query at `path` reads one of `names`.
fn names_part(engine: &Engine, path: &str, names: &Names) -> Result<bool, String> {
    if path.ends_with(QUERY) {
        let query = load_query(engine, path)?;
        return Ok(query.keys().iter().any(|key| names.contains_key(*key)));
    }
    let graph = load_graph(engine, path)?;
    let mut inputs = graph.signature.inputs.iter();
    Ok(inputs.any(|i| names.contains_key(&i.name)))
}

/// The file's text with `names` changed and all else as it was, comments too.
fn rewritten(path: &str, was: &str, names: &Names) -> Result<String, String> {
    if path.ends_with(PROFILE_EXTENSION) {
        in_place(was, names, |mut profile: Profile, names| {
            let variants = profile.variants.values_mut();
            for layer in std::iter::once(&mut profile.settings).chain(variants) {
                rename_entries(&mut layer.interests, names);
                rename_entries(&mut layer.keys, names);
            }
            Ok(profile)
        })
    } else if path.ends_with(QUERY) {
        in_place(was, names, |query: PositionQuery, names| {
            renamed_fields(&query, names)
        })
    } else if path.ends_with(TREE) {
        in_place(was, names, |tree: BehaviorTree, names| {
            let mut tree = renamed_fields(&tree, names)?;
            rename_entries(&mut tree.keys, names);
            Ok(tree)
        })
    } else {
        let mut graph = concordia_graph::read_graph(was).map_err(|e| e.to_string())?;
        rename_in_graph(&mut graph, names);
        concordia_graph::write_graph(&graph).map_err(|e| e.to_string())
    }
}

/// Changes only the quoted names that `rename` would: those where another name, put there alone,
/// is one that `rename` turns back. The result must read as `rename` of the whole.
fn in_place<T: Reflect + serde::de::DeserializeOwned + PartialEq + Clone>(
    was: &str,
    names: &Names,
    rename: impl Fn(T, &Names) -> Result<T, String>,
) -> Result<String, String> {
    const PROBE: &str = "a_name_no_file_has";
    let before: T = read(was)?;
    let mut places = Vec::new();
    for (from, to) in names {
        let quoted = format!("\"{from}\"");
        let back = Names::from([(PROBE.to_owned(), from.clone())]);
        for (at, _) in was.match_indices(&quoted) {
            let range = at + 1..at + 1 + from.len();
            let mut probed = was.to_owned();
            probed.replace_range(range.clone(), PROBE);
            // In a comment, nothing read differs.
            if let Ok(read) = read::<T>(&probed)
                && read != before
                && rename(read, &back)? == before
            {
                places.push((range, to));
            }
        }
    }
    places.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut text = was.to_owned();
    for (range, to) in places {
        text.replace_range(range, to);
    }
    match read::<T>(&text)? == rename(before, names)? {
        true => Ok(text),
        false => Err("a use of the key couldn't be changed in its text".into()),
    }
}

fn read<T: Reflect + serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    concordia_scene::read_document(text).map_err(|e| e.to_string())
}

fn rename_entries<T>(map: &mut BTreeMap<String, T>, names: &Names) {
    for (from, to) in names {
        if let Some(value) = map.remove(from) {
            map.insert(to.clone(), value);
        }
    }
}

/// `value` with every field that names a key changed.
fn renamed_fields<T>(value: &T, names: &Names) -> Result<T, String>
where
    T: Serialize + serde::de::DeserializeOwned,
{
    let mut json = serde_json::to_value(value).map_err(|e| e.to_string())?;
    rename_json(&mut json, names);
    serde_json::from_value(json).map_err(|e| e.to_string())
}

fn rename_json(value: &mut Value, names: &Names) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|v| rename_json(v, names)),
        Value::Object(fields) => {
            for (field, value) in fields {
                // `Key` is how a query's subject and a score's input say which key.
                let key = KEY_FIELDS.contains(&field.as_str()) || field == "Key";
                match value {
                    Value::String(name) if key => {
                        if let Some(to) = names.get(name) {
                            name.clone_from(to);
                        }
                    }
                    other => rename_json(other, names),
                }
            }
        }
        _ => {}
    }
}

/// Renames a Behavior graph's variables and where its nodes name them, or a scoring graph's inputs.
fn rename_in_graph(graph: &mut Graph, names: &Names) {
    let rename = |name: &mut String| {
        if let Some(to) = names.get(name) {
            name.clone_from(to);
        }
    };
    graph.variables.iter_mut().for_each(|v| rename(&mut v.name));
    graph
        .signature
        .inputs
        .iter_mut()
        .for_each(|i| rename(&mut i.name));
    let of_signature: BTreeSet<String> = graph
        .nodes
        .iter()
        .filter(|(_, node)| node.op == "graph.input")
        .map(|(id, _)| id.clone())
        .collect();
    for node in graph.nodes.values_mut() {
        let names_keys = node.op.starts_with("behavior.") || node.op.starts_with("utility.");
        for (pin, input) in &mut node.inputs {
            match input {
                Input::Value(Literal::Text(text)) => {
                    if names_keys && KEY_FIELDS.contains(&pin.as_str()) {
                        rename(text);
                    }
                }
                Input::Link(from, pin) if of_signature.contains(from) => rename(pin),
                _ => {}
            }
        }
    }
}

/// Every project file, but for hidden and build folders, sorted.
fn walk(dir: &Path, under: &str, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        // A link could lead out of the project, or round in a circle.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = format!("{under}{name}");
        if kind.is_dir() && !name.starts_with('.') && name != "target" {
            walk(&entry.path(), &format!("{path}/"), out);
        } else if kind.is_file() {
            out.push(path);
        }
    }
}

/// The lines of `paths` that hold one of `names` as quoted text.
fn mentions(project: &Path, paths: &[String], names: &Names) -> Vec<KeyMention> {
    let quoted: Vec<String> = names.keys().map(|name| format!("\"{name}\"")).collect();
    let mut found = Vec::new();
    for path in paths {
        let Ok(text) = std::fs::read_to_string(project.join(path)) else {
            continue;
        };
        for (line, text) in (1..).zip(text.lines()) {
            if quoted.iter().any(|q| text.contains(q)) {
                found.push(KeyMention {
                    path: path.clone(),
                    line,
                    text: text.trim().chars().take(200).collect(),
                });
            }
        }
    }
    found.truncate(MOST_MENTIONS);
    found
}
