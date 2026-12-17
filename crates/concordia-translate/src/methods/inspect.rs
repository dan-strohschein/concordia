//! The read-only methods: `translate.list`, `translate.inspect`, `translate.map` and
//! `translate.scaffold`.

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_interchange::UnitStatus;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::blueprint::{is_blueprint, k2_entry, k2_map, load, skeleton_files};
use super::files::{all_units, folder, invalid, maps, res_path};
use crate::blueprint::BlueprintModel;
use crate::gdscript::Structure;
use crate::maps::{ApiEntry, ApiStatus, Idiom, K2Entry};
use crate::project::{Edge, GodotProject};
use crate::scaffold;
use crate::scaffold::{Placeholder, Review};

/// List translation units (port/units) with status, note (why a unit stops short of its next status), oracle suites and, given the Godot source folder, each unit's script dependencies and whether all of them are verified or excluded (ready to translate).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TranslateList;

/// `translate.list` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TranslateListParams {
    /// The Godot project folder (absolute, or relative to the project); adds dependencies.
    pub source: Option<String>,
    /// Only units whose dependencies are all verified (needs source).
    pub ready: Option<bool>,
}

/// One unit in a list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct UnitSummary {
    /// Unit id.
    pub id: String,
    /// Status.
    pub status: UnitStatus,
    /// Singleton name, if any.
    pub singleton: Option<String>,
    /// Linked oracle suites.
    pub oracle_suites: Vec<String>,
    /// Linked playtests.
    pub playtests: Vec<String>,
    /// Why it stops short of its next status, if marked so.
    pub note: Option<String>,
    /// Why it is excluded from the port, if it is.
    pub reason: Option<String>,
    /// Unit ids of the scripts it depends on (with source).
    pub dependencies: Vec<String>,
    /// Every dependency is verified or excluded (with source).
    pub ready: Option<bool>,
}

/// `translate.list` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TranslateListResult {
    /// The units, by id.
    pub units: Vec<UnitSummary>,
}

impl Method for TranslateList {
    const NAME: &'static str = "translate.list";
    const MUTATES: bool = false;
    type Params = TranslateListParams;
    type Result = TranslateListResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: TranslateListParams,
    ) -> Result<TranslateListResult, ApiError> {
        let units = all_units(engine)?;
        let project = match &p.source {
            Some(source) => Some(scan(engine, source)?),
            None if p.ready == Some(true) => {
                return Err(invalid("ready needs source (the Godot project folder)").at("/ready"));
            }
            None => None,
        };
        let status = |id: &str| units.iter().find(|u| u.id == id).map(|u| u.status);
        let mut out = Vec::new();
        for u in &units {
            let dependencies = project
                .as_ref()
                .map(|pr| script_dependencies(pr, &u.source))
                .unwrap_or_default();
            let ready = project.as_ref().map(|_| {
                dependencies
                    .iter()
                    .all(|d| matches!(status(d), Some(UnitStatus::Verified | UnitStatus::Excluded)))
            });
            if p.ready == Some(true) && ready != Some(true) {
                continue;
            }
            out.push(UnitSummary {
                id: u.id.clone(),
                status: u.status,
                singleton: u.singleton.clone(),
                oracle_suites: u.oracle_suites.clone(),
                playtests: u.playtests.clone(),
                note: u.note.clone(),
                reason: u.reason.clone(),
                dependencies,
                ready,
            });
        }
        Ok(TranslateListResult { units: out })
    }
}

/// Unit ids (source-relative script paths) a script depends on, directly or through scenes.
fn script_dependencies(project: &GodotProject, source: &str) -> Vec<String> {
    let manifest = crate::project::SliceManifest {
        entries: vec![res_path(source)],
    };
    let own = source.trim_start_matches("res://");
    project
        .graph()
        .closure_scripts(&manifest)
        .unwrap_or_default()
        .into_iter()
        .filter(|f| f != own)
        .collect()
}

fn scan(engine: &Engine, source: &str) -> Result<GodotProject, ApiError> {
    let root = folder(engine, source)?;
    GodotProject::scan(&root, &maps()?.api).map_err(invalid)
}

/// The structure of a GDScript file (classes, signals, enums, constants, exports, functions, regions, await/emit/tween/timer sites with idiom hints, Godot API calls with mapping status, and its dependencies); or, for an Unreal Blueprint dump (`blueprints/X.json` in a bundle), its model: components, variables, events, functions, timelines and nodes by member reference.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TranslateInspect;

/// `translate.inspect` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TranslateInspectParams {
    /// The Godot project folder or Unreal bundle (absolute, or relative to the project).
    pub source: String,
    /// The script, `scripts/door.gd` or `res://scripts/door.gd` (a unit id works), or a
    /// Blueprint dump, `blueprints/BP_Door.json`.
    pub script: String,
}

/// `translate.inspect` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TranslateInspectResult {
    /// A GDScript's structure (versioned).
    pub structure: Option<Structure>,
    /// A Blueprint's model (versioned).
    pub blueprint: Option<BlueprintModel>,
    /// What the script depends on.
    pub dependencies: Vec<Edge>,
    /// What depends on it.
    pub dependents: Vec<Edge>,
}

impl Method for TranslateInspect {
    const NAME: &'static str = "translate.inspect";
    const MUTATES: bool = false;
    type Params = TranslateInspectParams;
    type Result = TranslateInspectResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: TranslateInspectParams,
    ) -> Result<TranslateInspectResult, ApiError> {
        if is_blueprint(&p.script) {
            let dump = load(engine, &p.source, &p.script)?;
            return Ok(TranslateInspectResult {
                structure: None,
                blueprint: Some(BlueprintModel::of(&dump)),
                dependencies: Vec::new(),
                dependents: Vec::new(),
            });
        }
        let project = scan(engine, &p.source)?;
        let path = res_path(&p.script);
        let structure = project
            .scripts()
            .find(|(k, _)| **k == path)
            .map(|(_, s)| s.clone())
            .ok_or_else(|| invalid(format!("no script {path} in {}", p.source)).at("/script"))?;
        let graph = project.graph();
        Ok(TranslateInspectResult {
            structure: Some(structure),
            blueprint: None,
            dependencies: graph.edges_from(&path).cloned().collect(),
            dependents: graph.edges_to(&path).cloned().collect(),
        })
    }
}

/// Look up how a Godot API (e.g. "CharacterBody3D.move_and_slide", resolved through base classes) or a GDScript idiom (e.g. "await_timer") translates: engine targets, rule, notes and a Rust example; or how an Unreal Blueprint node (e.g. "KismetMathLibrary::Lerp") transliterates to a graph node, with pins, semantics and coordinate notes; or list entries by status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TranslateMap;

/// `translate.map` params (one of them, or none to list everything).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TranslateMapParams {
    /// `Class.member`.
    pub godot: Option<String>,
    /// An idiom key.
    pub idiom: Option<String>,
    /// A Blueprint node: `Class::Member`, or a node class (`K2Node_Timeline`).
    pub k2: Option<String>,
    /// Only entries with this status.
    pub status: Option<ApiStatus>,
}

/// `translate.map` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TranslateMapResult {
    /// API entries.
    pub entries: Vec<ApiEntry>,
    /// Idioms (the asked one, or those the entries follow).
    pub idioms: Vec<Idiom>,
    /// Blueprint node entries (the asked one, or all when listing).
    pub k2: Vec<K2Entry>,
}

impl Method for TranslateMap {
    const NAME: &'static str = "translate.map";
    const MUTATES: bool = false;
    type Params = TranslateMapParams;
    type Result = TranslateMapResult;

    fn call(
        _: &mut Engine,
        _: &CallCtx,
        p: TranslateMapParams,
    ) -> Result<TranslateMapResult, ApiError> {
        let maps = maps()?;
        let k2 = match &p.k2 {
            Some(key) => vec![k2_entry(&k2_map()?, key)?],
            None if p.godot.is_some() || p.idiom.is_some() || p.status.is_some() => Vec::new(),
            None => k2_map()?.entries,
        };
        let entries: Vec<ApiEntry> = match &p.godot {
            Some(key) => vec![lookup(&maps.api, key)?.clone()],
            None if p.idiom.is_some() || p.k2.is_some() => Vec::new(),
            None => maps
                .api
                .entries
                .iter()
                .filter(|e| p.status.is_none_or(|s| e.status == s))
                .cloned()
                .collect(),
        };
        let idioms = match &p.idiom {
            Some(key) => vec![
                maps.idioms
                    .get(key)
                    .cloned()
                    .ok_or_else(|| invalid(format!("no idiom {key}")).at("/idiom"))?,
            ],
            None => entries
                .iter()
                .filter_map(|e| e.idiom.as_deref())
                .filter_map(|k| maps.idioms.get(k).cloned())
                .fold(Vec::new(), |mut v, i| {
                    if !v.contains(&i) {
                        v.push(i);
                    }
                    v
                }),
        };
        Ok(TranslateMapResult {
            entries,
            idioms,
            k2,
        })
    }
}

/// The entry for `Class.member`, through the class's ancestors.
fn lookup<'a>(api: &'a crate::maps::ApiMap, key: &str) -> Result<&'a ApiEntry, ApiError> {
    let (class, member) = key
        .rsplit_once('.')
        .ok_or_else(|| invalid(format!("{key:?} is not Class.member")).at("/godot"))?;
    api.resolve_member(class, member).ok_or_else(|| {
        let near: Vec<&str> = api
            .by_member(member)
            .into_iter()
            .map(|e| e.godot.as_str())
            .collect();
        invalid(format!(
            "no map entry for {key}; same member elsewhere: {near:?}"
        ))
        .at("/godot")
    })
}

/// Scaffolds that fail first: a Rust module skeleton for a script, and one todo!() test per test("label") group of each GDScript suite; for a Blueprint dump, a .graph.ron per graph with mapped nodes transliterated and the rest as translate.placeholder nodes (which fail checking until replaced). Returns the files; write them with file edits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TranslateScaffold;

/// A GDScript suite to scaffold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ScaffoldSuite {
    /// The suite script, relative to the source folder.
    pub path: String,
    /// The suite's name in the runner's output (`[Name] label: ...`).
    pub name: String,
}

/// `translate.scaffold` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TranslateScaffoldParams {
    /// The Godot project folder or Unreal bundle (absolute, or relative to the project).
    pub source: String,
    /// The script to skeleton (omit for suites only); a Blueprint dump gives graphs.
    pub script: Option<String>,
    /// Suites to scaffold.
    #[serde(default)]
    pub suites: Vec<ScaffoldSuite>,
}

/// One generated file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ScaffoldFile {
    /// Suggested path in the game crate.
    pub path: String,
    /// Its text.
    pub text: String,
}

/// `translate.scaffold` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TranslateScaffoldResult {
    /// The files.
    pub files: Vec<ScaffoldFile>,
    /// Blueprint nodes left as placeholders.
    pub placeholders: Vec<Placeholder>,
    /// Transliterated Blueprint nodes to review (approximate map entries).
    pub review: Vec<Review>,
}

impl Method for TranslateScaffold {
    const NAME: &'static str = "translate.scaffold";
    const MUTATES: bool = false;
    type Params = TranslateScaffoldParams;
    type Result = TranslateScaffoldResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: TranslateScaffoldParams,
    ) -> Result<TranslateScaffoldResult, ApiError> {
        if let Some(script) = p.script.as_deref().filter(|s| is_blueprint(s)) {
            if !p.suites.is_empty() {
                return Err(invalid("a Blueprint has no GDScript suites").at("/suites"));
            }
            return skeleton_files(&load(engine, &p.source, script)?);
        }
        let root = folder(engine, &p.source)?;
        if p.script.is_none() && p.suites.is_empty() {
            return Err(invalid("name a script, suites, or both").at("/script"));
        }
        let api = maps()?.api;
        let read = |rel: &str, at: &str| {
            std::fs::read_to_string(root.join(rel.trim_start_matches("res://")))
                .map_err(|e| invalid(format!("{rel}: {e}")).at(at))
        };
        let mut files = Vec::new();
        if let Some(script) = &p.script {
            let structure =
                crate::gdscript::structure(&read(script, "/script")?, &api).map_err(invalid)?;
            files.push(ScaffoldFile {
                path: format!("src/{}.rs", stem(script)),
                text: scaffold::module(&structure, &res_path(script)).map_err(invalid)?,
            });
        }
        for (i, suite) in p.suites.iter().enumerate() {
            let at = format!("/suites/{i}");
            let text = scaffold::suite(&read(&suite.path, &at)?, &suite.name)
                .map_err(|e| invalid(e).at(at))?;
            files.push(ScaffoldFile {
                path: format!("tests/oracle_{}.rs", stem(&suite.path)),
                text,
            });
        }
        Ok(TranslateScaffoldResult {
            files,
            placeholders: Vec::new(),
            review: Vec::new(),
        })
    }
}

/// `scripts/door.gd` → `door`.
fn stem(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().replace(['-', ' ', '.'], "_"))
        .unwrap_or_default()
}
