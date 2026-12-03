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
    /// A float parameter (a non-finite player value reads as the default).
    fn float(&self, name: &str) -> Option<f32> {
        let Some(Parameter::Float(default)) = self.parameters.get(name) else {
            return None;
        };
        let set = self.player.floats.get(name).copied();
        Some(set.filter(|v| v.is_finite()).unwrap_or(*default))
    }

    fn int(&self, name: &str) -> Option<i32> {
        let Some(Parameter::Int(default)) = self.parameters.get(name) else {
            return None;
        };
        Some(self.player.ints.get(name).copied().unwrap_or(*default))
    }

    fn bool(&self, name: &str) -> Option<bool> {
        let Some(Parameter::Bool(default)) = self.parameters.get(name) else {
            return None;
        };
        Some(self.player.bools.get(name).copied().unwrap_or(*default))
    }

    fn fired(&self, name: &str) -> bool {
        matches!(self.parameters.get(name), Some(Parameter::Trigger))
            && self.player.triggers.iter().any(|t| t == name)
    }
}
