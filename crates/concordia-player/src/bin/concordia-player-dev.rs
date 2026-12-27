//! `concordia-player-dev`: the stock player with the Engine API on localhost, for
//! `concordia package --dev` (ADR-0400 D8).

fn main() -> std::process::ExitCode {
    concordia_player::run(concordia_player::GameCode::new())
}
