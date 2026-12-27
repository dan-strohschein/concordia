//! The stock player a game without native code ships (M19 19.9): where it is found, and the checks
//! that it is the build asked for. A player that serves the Engine API never ships in a normal
//! package (ADR-0400 D8).

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::error::{PackageError, io};
use crate::native::{PLAYER_BIN, engine_checkout};
use crate::notices::check_player_notices;
use crate::package::ENGINE_VERSION;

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

/// What a player binary says about its build (`--describe-build`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerInfo {
    /// The engine's version.
    pub engine_version: String,
    /// It serves the Engine API on localhost.
    pub engine_api: bool,
    /// It was built with optimizations.
    pub optimized: bool,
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
    /// The binary, found and checked.
    pub(crate) fn find(&self) -> Result<PathBuf, PackageError> {
        match self {
            Self::Given(path) => existing(path),
            Self::Checked { path, dev } => {
                let player = match path {
                    Some(path) => existing(path)?,
                    None => installed(*dev, &places())?,
                };
                check(&player, &PlayerInfo::of(&player)?, *dev)?;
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

/// Refuses a player of another engine version, or whose Engine API isn't what was asked for.
fn check(player: &Path, info: &PlayerInfo, dev: bool) -> Result<(), PackageError> {
    let refuse = |why: String| {
        let how = build_command(dev);
        Err(PackageError::Player(format!(
            "{} {why}; build the right one with `{how}`",
            player.display()
        )))
    };
    if info.engine_version != ENGINE_VERSION {
        let theirs = &info.engine_version;
        return refuse(format!("is version {theirs}, not {ENGINE_VERSION}"));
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

/// The player's file name: `concordia-player`, or `concordia-player-dev`.
fn file_name(dev: bool) -> String {
    let suffix = if dev { DEV_SUFFIX } else { "" };
    format!("{PLAYER_BIN}{suffix}{}", std::env::consts::EXE_SUFFIX)
}

/// How an engine checkout builds that player.
fn build_command(dev: bool) -> String {
    let features = if dev { " --features dev" } else { "" };
    format!(
        "cargo build --release -p {PLAYER_BIN}{features} --bin {PLAYER_BIN}{}",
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
fn installed(dev: bool, places: &[PathBuf]) -> Result<PathBuf, PackageError> {
    let name = file_name(dev);
    let found = places.iter().map(|p| p.join(&name)).find(|p| p.is_file());
    found.ok_or_else(|| {
        let looked: Vec<String> = places.iter().map(|p| p.display().to_string()).collect();
        PackageError::Player(format!(
            "no {name} to ship. It is looked for in {}. In an engine checkout, build it with \
             `{}`, or set {PLAYER_DIR_ENV} to the folder holding it and its {name}.notices.txt",
            looked.join(", "),
            build_command(dev)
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
            optimized: true,
        }
    }

    /// A player that serves the Engine API never ships in a normal package, nor one that doesn't
    /// in a dev one, nor another version's.
    #[test]
    fn only_the_player_asked_for_ships() {
        let player = Path::new("p");
        check(player, &info(false), false).unwrap();
        check(player, &info(true), true).unwrap();
        let normal = check(player, &info(true), false).unwrap_err().to_string();
        assert!(normal.contains("serves the Engine API"), "{normal}");
        let dev = check(player, &info(false), true).unwrap_err().to_string();
        assert!(dev.contains("--features dev"), "{dev}");
        let old = PlayerInfo {
            engine_version: "0.0.0-old".into(),
            ..info(false)
        };
        let old = check(player, &old, false).unwrap_err().to_string();
        assert!(old.contains("0.0.0-old"), "{old}");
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
        let player = full.join(file_name(false));
        std::fs::write(&player, "").unwrap();
        let places = [empty.clone(), full];
        assert_eq!(installed(false, &places).unwrap(), player);
        let e = installed(true, &places).unwrap_err().to_string();
        assert!(e.contains(&empty.display().to_string()), "{e}");
        assert!(e.contains("--bin concordia-player-dev"), "{e}");
        assert!(e.contains(PLAYER_DIR_ENV), "{e}");
    }
}
