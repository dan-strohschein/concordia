//! Oracle suite `GameState` (`oracle/godot/test_game_state.gd`), scaffolded by
//! `translate.scaffold` and translated: the same labels and assertions as the Godot runner's.

use concordia_translate_harness::oracle;
use grove_port::game_state::GameState;

#[test]
fn starts_at_zero() {
    oracle("GameState", "starts at zero", |t| {
        t.equal(GameState::default().score, 0, "score");
    });
}

#[test]
fn add_score_adds_and_announces_the_new_score() {
    oracle(
        "GameState",
        "add_score adds and announces the new score",
        |t| {
            let mut state = GameState::default();
            let mut heard = Vec::new();
            heard.push(state.add_score(1).score);
            t.equal(state.score, 1, "score after 1");
            heard.push(state.add_score(3).score);
            t.equal(state.score, 4, "score after 3 more");
            t.check(heard == [1, 4], "score_changed values");
        },
    );
}
