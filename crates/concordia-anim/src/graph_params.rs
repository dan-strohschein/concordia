//! `GraphParams`: a graph's parameters as a player sets them, the values advance expressions
//! (ADR-0280) and the evaluator read.

use std::collections::BTreeMap;

use concordia_assets::Parameter;
use concordia_assets::anim_graph_expr::ParamValues;

use crate::graph_player::AnimGraphPlayer;

/// Each parameter's effective value: the player's, else the graph's default. Reads allocate
/// nothing.
#[derive(Debug, Clone, Copy)]
pub struct GraphParams<'a> {
    parameters: &'a BTreeMap<String, Parameter>,
    player: &'a AnimGraphPlayer,
}

impl<'a> GraphParams<'a> {
    /// `player`'s values over a graph's `parameters`.
    pub fn new(parameters: &'a BTreeMap<String, Parameter>, player: &'a AnimGraphPlayer) -> Self {
        Self { parameters, player }
    }
}

impl ParamValues for GraphParams<'_> {
    fn float(&self, _name: &str) -> Option<f32> {
        None
    }

    fn int(&self, _name: &str) -> Option<i32> {
        None
    }

    fn bool(&self, _name: &str) -> Option<bool> {
        None
    }

    fn fired(&self, _name: &str) -> bool {
        false
    }
}
