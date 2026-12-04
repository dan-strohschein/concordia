//! `res://scripts/game_state.gd` (the `GameState` autoload): the run's score. The autoload is an
//! entity named `GameState`; `add_score` calls become `AddScore` signals to it.

use concordia_reflect::Reflect;
use concordia_script_guest::RunCtx;
use serde::{Deserialize, Serialize};

/// GDScript class `GameState` (res://scripts/game_state.gd:1).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "grove.GameState", default)]
pub struct GameState {
    /// `var score: int = 0` (res://scripts/game_state.gd:6).
    pub score: i64,
}

/// Signal (to the `GameState` entity): `GameState.add_score(amount)`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "grove.AddScore", default)]
pub struct AddScore {
    /// Points to add.
    pub amount: i64,
}

/// Signal `score_changed(score)` (res://scripts/game_state.gd:4), on the `GameState` entity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "grove.ScoreChanged", default)]
pub struct ScoreChanged {
    /// The new score.
    pub score: i64,
}

impl GameState {
    /// GDScript `func add_score` (res://scripts/game_state.gd:10): the announced new score.
    pub fn add_score(&mut self, amount: i64) -> ScoreChanged {
        self.score = self.score.wrapping_add(amount);
        ScoreChanged { score: self.score }
    }
}

/// `grove.game_state`: applies each delivered `AddScore` in raise order and announces it.
pub(crate) fn run(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let adds = ctx.signals::<AddScore>()?;
    if adds.is_empty() {
        return Ok(());
    }
    let ids = ctx.ids().to_vec();
    let mut states: Vec<GameState> = ctx.read()?;
    for (target, add) in adds {
        let Some(row) = ids.iter().position(|id| *id == target) else {
            continue;
        };
        let changed = states[row].add_score(add.amount);
        ctx.signal(target, &changed)?;
    }
    ctx.write(&states)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_score_wraps_like_a_gdscript_int() {
        let mut state = GameState { score: i64::MAX };
        assert_eq!(state.add_score(1).score, i64::MIN);
        assert_eq!(state.add_score(-1).score, i64::MAX);
    }
}
