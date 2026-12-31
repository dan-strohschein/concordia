//! The stock player or server a game without native code ships (M19 19.9): where it is found, and the checks
//! that it is the build asked for. A player that serves the Engine API never ships in a normal
//! package (ADR-0400 D8).

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{PackageError, io};
use crate::native::engine_checkout;
use crate::notices::check_player_notices;
use crate::package::{ENGINE_VERSION, PlayerInfo};
use crate::program::Program;

/// Names a folder holding the player binaries, looked in first.
pub const PLAYER_DIR_ENV: &str = "CONCORDIA_PLAYER_DIR";
/// The hidden player flag that prints its [`PlayerInfo`].
const DESCRIBE_FLAG: &str = "--describe-build";
/// What a dev player's name adds to the stock one's.
const DEV_SUFFIX: &str = "-dev";

/// The stock player to ship. It is looked for only when the game needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StockPlayer {
    /// This binary, unchecked.
    Given(PathBuf),
    /// A binary checked to be this engine's build, serving the Engine API exactly when `dev`.
    Checked {
        /// The binary (`None`: the one installed with the engine).
        path: Option<PathBuf>,
        /// The `--dev` player.
        dev: bool,
    },
}

impl PlayerInfo {
    /// Asks the binary `player`.
    pub fn of(player: &Path) -> Result<Self, PackageError> {
        let out = Command::new(player)
            .arg(DESCRIBE_FLAG)
            .output()
            .map_err(|e| io(player, e))?;
        let unknown = || {
            PackageError::Player(format!(
                "{} is not this engine's player (it doesn't answer {DESCRIBE_FLAG})",
                player.display()
            ))
        };
        if !out.status.success() {
            return Err(unknown());
        }
        serde_json::from_slice(&out.stdout).map_err(|_| unknown())
    }
}

impl StockPlayer {
    /// The binary of `program`, found and checked.
    pub(crate) fn find(&self, program: Program) -> Result<PathBuf, PackageError> {
        match self {
            Self::Given(path) => existing(path),
            Self::Checked { path, dev } => {
                let player = match path {
                    Some(path) => existing(path)?,
                    None => installed(program, *dev, &places())?,
                };
                check(&player, &PlayerInfo::of(&player)?, program, *dev)?;
                check_player_notices(&player)?;
                Ok(player)
            }
        }
    }
}

fn existing(path: &Path) -> Result<PathBuf, PackageError> {
    match path.is_file() {
        true => Ok(path.to_path_buf()),
        false => Err(io(path, "the player binary is not a file")),
    }
}

/// Refuses a binary of another engine version, whose Engine API isn't what was asked for, or that
/// is a server with a renderer in it.
fn check(
    player: &Path,
    info: &PlayerInfo,
    program: Program,
    dev: bool,
) -> Result<(), PackageError> {
    let refuse = |why: String| {
        let how = build_command(program, dev);
        Err(PackageError::Player(format!(
            "{} {why}; build the right one with `{how}`",
            player.display()
        )))
    };
    if info.engine_version != ENGINE_VERSION {
        let theirs = &info.engine_version;
        return refuse(format!("is version {theirs}, not {ENGINE_VERSION}"));
    }
    if program == Program::Server && info.renderer {
        return refuse(
            "links the renderer, because it was built together with other crates".into(),
        );
    }
    match (info.engine_api, dev) {
        (true, false) => refuse(
            "serves the Engine API, so it can't ship in a normal package (use --dev for a dev build)"
                .into(),
        ),
        (false, true) => refuse("doesn't serve the Engine API a dev build needs".into()),
        _ => Ok(()),
    }
}

/// The binary's file name: `concordia-player`, `concordia-player-dev` or `concordia-server`.
fn file_name(program: Program, dev: bool) -> String {
    let suffix = if dev { DEV_SUFFIX } else { "" };
    format!("{}{suffix}{}", program.bin(), std::env::consts::EXE_SUFFIX)
}

/// How an engine checkout builds that binary.
fn build_command(program: Program, dev: bool) -> String {
    let features = if dev { " --features dev" } else { "" };
    let bin = program.bin();
    format!(
        "cargo build --release -p {bin}{features} --bin {bin}{}",
        if dev { DEV_SUFFIX } else { "" }
    )
}

/// Where a player is looked for: `$CONCORDIA_PLAYER_DIR`, beside this program, then the engine
/// checkout's release builds.
fn places() -> Vec<PathBuf> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.to_path_buf()));
    let checkout = engine_checkout(None)
        .ok()
        .map(|dir| dir.join("target/release"));
    std::env::var_os(PLAYER_DIR_ENV)
        .map(PathBuf::from)
        .into_iter()
        .chain(beside)
        .chain(checkout)
        .collect()
}

/// The first player in `places`.
fn installed(program: Program, dev: bool, places: &[PathBuf]) -> Result<PathBuf, PackageError> {
    let name = file_name(program, dev);
    let found = places.iter().map(|p| p.join(&name)).find(|p| p.is_file());
    found.ok_or_else(|| {
        let looked: Vec<String> = places.iter().map(|p| p.display().to_string()).collect();
        PackageError::Player(format!(
            "no {name} to ship. It is looked for in {}. In an engine checkout, build it with \
             `{}`, or set {PLAYER_DIR_ENV} to the folder holding it and its {name}.notices.txt",
            looked.join(", "),
            build_command(program, dev)
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(engine_api: bool) -> PlayerInfo {
        PlayerInfo {
            engine_version: ENGINE_VERSION.into(),
            engine_api,
            renderer: true,
            optimized: true,
        }
    }

    /// A player that serves the Engine API never ships in a normal package, nor one that doesn't
    /// in a dev one, nor another version's.
    #[test]
    fn only_the_player_asked_for_ships() {
        let player = Path::new("p");
        check(player, &info(false), Program::Player, false).unwrap();
        check(player, &info(true), Program::Player, true).unwrap();
        let normal = check(player, &info(true), Program::Player, false)
            .unwrap_err()
            .to_string();
        assert!(normal.contains("serves the Engine API"), "{normal}");
        let dev = check(player, &info(false), Program::Player, true)
            .unwrap_err()
            .to_string();
        assert!(dev.contains("--features dev"), "{dev}");
        let old = PlayerInfo {
            engine_version: "0.0.0-old".into(),
            ..info(false)
        };
        let old = check(player, &old, Program::Player, false)
            .unwrap_err()
            .to_string();
        assert!(old.contains("0.0.0-old"), "{old}");
        let server = |info: &PlayerInfo| check(player, info, Program::Server, false);
        let heavy = server(&info(false)).unwrap_err().to_string();
        assert!(heavy.contains("links the renderer"), "{heavy}");
        assert!(heavy.contains("-p concordia-server"), "{heavy}");
        let lean = PlayerInfo {
            renderer: false,
            ..info(false)
        };
        server(&lean).unwrap();
    }

    /// The first folder holding the player wins; none is an error that says where it looked and
    /// how to build it.
    #[test]
    fn a_missing_player_says_where_it_looked_and_how_to_build_it() {
        let dir = tempfile::tempdir().unwrap();
        let (empty, full) = (dir.path().join("empty"), dir.path().join("full"));
        for folder in [&empty, &full] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let player = full.join(file_name(Program::Player, false));
        std::fs::write(&player, "").unwrap();
        let places = [empty.clone(), full];
        assert_eq!(installed(Program::Player, false, &places).unwrap(), player);
        let e = installed(Program::Player, true, &places)
            .unwrap_err()
            .to_string();
        assert!(e.contains(&empty.display().to_string()), "{e}");
        assert!(e.contains("--bin concordia-player-dev"), "{e}");
        assert!(e.contains(PLAYER_DIR_ENV), "{e}");
    }
}
