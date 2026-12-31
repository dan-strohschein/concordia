//! The stock server: a game without native code.

fn main() -> std::process::ExitCode {
    concordia_server::run(concordia_server::GameCode::new())
}
