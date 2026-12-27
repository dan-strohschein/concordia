//! `concordia-player`: the stock player, for games without native code (M19).

fn main() -> std::process::ExitCode {
    concordia_player::run(concordia_player::GameCode::new())
}
