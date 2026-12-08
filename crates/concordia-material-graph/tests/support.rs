//! Building shader graphs in tests.

#![allow(dead_code, reason = "each test file uses a subset")]

use std::collections::BTreeMap;

use concordia_graph::{Input, Literal, Node};
use concordia_material_graph::{ShaderGraph, ShaderIn, ShaderProgram};

/// A node of `op` with `inputs`.
pub fn node(op: &str, inputs: &[(&str, Input)]) -> Node {
    Node {
        op: op.to_owned(),
        inputs: inputs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
    }
}

/// A link to `node`'s `pin`.
pub fn link(node: &str, pin: &str) -> Input {
    Input::Link(node.to_owned(), pin.to_owned())
}

/// A float value.
pub fn f(x: f64) -> Input {
    Input::Value(Literal::Float(x))
}

/// A graph of `nodes` and `drives`.
pub fn graph(nodes: &[(&str, Node)], drives: &[(&str, Input)]) -> ShaderGraph {
    ShaderGraph {
        nodes: nodes
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
        drives: drives
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
    }
}

/// A one-slab material's drivable inputs (`surface.*`) plus a blend's `mix`.
pub fn targets() -> BTreeMap<String, u8> {
    let mut t: BTreeMap<String, u8> = [
        ("base_color", 4),
        ("metallic", 1),
        ("roughness", 1),
        ("normal", 3),
        ("emissive", 3),
    ]
    .into_iter()
    .map(|(k, w)| (format!("surface.{k}"), w))
    .collect();
    t.insert("blend.mix".to_owned(), 1);
    t
}

/// Compiles `g` against [`targets`].
pub fn compile(g: &ShaderGraph) -> ShaderProgram {
    ShaderProgram::compile(g, &targets()).unwrap_or_else(|e| panic!("compile: {e:?}"))
}

/// A point facing the camera straight on, at `uv`.
pub fn point(uv: [f32; 2]) -> ShaderIn {
    ShaderIn {
        uv0: uv,
        uv1: uv,
        world: [1.0, 2.0, 3.0],
        normal: [0.0, 0.0, 1.0],
        object_normal: [0.0, 0.0, 1.0],
        view: [0.0, 0.0, 1.0],
        camera: [1.0, 2.0, 8.0],
        ..ShaderIn::default()
    }
}

/// Runs `p` at `input` with no textures (every texel opaque white).
pub fn run(p: &ShaderProgram, input: &ShaderIn) -> BTreeMap<String, [f32; 4]> {
    p.eval(input, &|_, _| [1.0; 4])
        .into_iter()
        .map(|d| (d.target, d.value.c))
        .collect()
}
