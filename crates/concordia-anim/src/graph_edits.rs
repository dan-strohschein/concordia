//! The Animation Blueprint editor's reads and edits (M20 20.10, ADR-0422): `animgraph.read`,
//! `animgraph.validate` and `animgraph.apply`. A graph may be written while it doesn't validate
//! yet (graphs are built in steps); every result carries its diagnostics.

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_assets::{
    AnimGraph, AnimGraphDiagnostic, AnimGraphEdit, apply_graph_edits, read_animgraph_shape,
    write_animgraph_shape,
};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::key_methods::invalid;

/// The animation graph file extension.
pub const ANIMGRAPH_EXTENSION: &str = ".animgraph.ron";

/// Read an .animgraph.ron graph (parameters, nodes, root, editor layout) and what's wrong with it. The graph comes back even when it doesn't validate; `ok` says whether it does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimGraphRead;

/// `animgraph.read` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GraphReadParams {
    /// Project-relative .animgraph.ron file, e.g. "assets/anim/hero.animgraph.ron".
    pub path: String,
}

/// `animgraph.read` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GraphReadResult {
    /// The graph (version 1 text reads as version 2).
    pub graph: AnimGraph,
    /// It validates: it imports and plays.
    pub ok: bool,
    /// Every problem, in the order validation finds them.
    pub diagnostics: Vec<AnimGraphDiagnostic>,
}

impl Method for AnimGraphRead {
    const NAME: &'static str = "animgraph.read";
    const MUTATES: bool = false;
    type Params = GraphReadParams;
    type Result = GraphReadResult;

    fn call(
        engine: &mut Engine,
        _ctx: &CallCtx,
        p: GraphReadParams,
    ) -> Result<GraphReadResult, ApiError> {
        let graph = read_graph(engine, &p.path)?
            .ok_or_else(|| invalid(format!("{} doesn't exist", p.path)).at("/path"))?;
        let (ok, diagnostics) = diagnose(&graph);
        Ok(GraphReadResult {
            graph,
            ok,
            diagnostics,
        })
    }
}

/// Check an animation graph without writing anything: a file by "path", or a graph given inline as "graph" (exactly one). Returns whether it validates and every problem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimGraphValidate;

/// `animgraph.validate` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GraphValidateParams {
    /// Project-relative .animgraph.ron file.
    #[serde(default)]
    pub path: Option<String>,
    /// A graph to check as given.
    #[serde(default)]
    pub graph: Option<AnimGraph>,
}

/// `animgraph.validate` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GraphValidateResult {
    /// It validates.
    pub ok: bool,
    /// Every problem, in the order validation finds them.
    pub diagnostics: Vec<AnimGraphDiagnostic>,
}

impl Method for AnimGraphValidate {
    const NAME: &'static str = "animgraph.validate";
    const MUTATES: bool = false;
    type Params = GraphValidateParams;
    type Result = GraphValidateResult;

    fn call(
        engine: &mut Engine,
        _ctx: &CallCtx,
        p: GraphValidateParams,
    ) -> Result<GraphValidateResult, ApiError> {
        let graph = match (p.path, p.graph) {
            (Some(path), None) => read_graph(engine, &path)?
                .ok_or_else(|| invalid(format!("{path} doesn't exist")).at("/path"))?,
            (None, Some(graph)) => graph,
            _ => return Err(invalid("give exactly one of `path` and `graph`").at("")),
        };
        let (ok, diagnostics) = diagnose(&graph);
        Ok(GraphValidateResult { ok, diagnostics })
    }
}

/// Edit an .animgraph.ron graph with structured edits, all or nothing, as one undo step. Node edits: AddNode, RemoveNode (unplugs it everywhere), RenameNode (rewrites every reference), SetNode, Connect (a node's pin: a, b, base, shot, input, inputs/<i>, states/<state>; no child unplugs; loops are refused), SetRoot. Parameter edits: AddParameter, SetParameter, RenameParameter (rewrites nodes, conditions and expressions), RemoveParameter (only when nothing reads it). State machine edits: AddState, RemoveState, RenameState, SetStart, AddTransition, SetTransition, RemoveTransition, MoveTransition. SetPosition places a node or state in the editor. A missing file starts an empty graph. The graph is written even when it doesn't validate yet; its diagnostics come back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimGraphApply;

/// `animgraph.apply` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GraphApplyParams {
    /// Project-relative .animgraph.ron file.
    pub path: String,
    /// The edits, applied in order.
    pub edits: Vec<AnimGraphEdit>,
    /// Who is editing (default: the session's actor).
    #[serde(default)]
    pub actor: Option<Actor>,
}

/// `animgraph.apply` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct GraphApplyResult {
    /// The file's text changed (one undo step).
    pub written: bool,
    /// The graph as it now stands validates.
    pub ok: bool,
    /// What to fix next.
    pub diagnostics: Vec<AnimGraphDiagnostic>,
}

impl Method for AnimGraphApply {
    const NAME: &'static str = "animgraph.apply";
    const MUTATES: bool = true;
    type Params = GraphApplyParams;
    type Result = GraphApplyResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: GraphApplyParams,
    ) -> Result<GraphApplyResult, ApiError> {
        if p.edits.is_empty() {
            return Err(invalid("give at least one edit").at("/edits"));
        }
        let mut graph = read_graph(engine, &p.path)?.unwrap_or_default();
        apply_graph_edits(&mut graph, &p.edits)
            .map_err(|(i, e)| invalid(e.message).at(format!("/edits/{i}{}", e.pointer)))?;
        let text =
            write_animgraph_shape(&graph).map_err(|e| invalid(e.to_string()).at("/edits"))?;
        let written = engine.write_text(ctx, Self::NAME, &p.path, ANIMGRAPH_EXTENSION, &text)?;
        let (ok, diagnostics) = diagnose(&graph);
        Ok(GraphApplyResult {
            written,
            ok,
            diagnostics,
        })
    }
}

/// The graph in `path` (`None`: no such file); text that isn't a graph is refused at `/path`.
fn read_graph(engine: &Engine, path: &str) -> Result<Option<AnimGraph>, ApiError> {
    engine
        .read_text(path, ANIMGRAPH_EXTENSION)?
        .map(|text| {
            read_animgraph_shape(&text).map_err(|e| invalid(format!("{path}: {e}")).at("/path"))
        })
        .transpose()
}

/// Whether `graph` validates, and its problems.
fn diagnose(graph: &AnimGraph) -> (bool, Vec<AnimGraphDiagnostic>) {
    let diagnostics: Vec<AnimGraphDiagnostic> = graph
        .diagnostics()
        .iter()
        .map(AnimGraphDiagnostic::from)
        .collect();
    (diagnostics.is_empty(), diagnostics)
}
