//! Which program a package ships.

/// The program that plays a package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Program {
    /// `concordia-player`: the game in a window.
    #[default]
    Player,
    /// `concordia-server`: hosts the game for its players (M22 22.4b). Its package has no shaders.
    Server,
}

impl Program {
    /// Its crate's and its binary's name.
    pub fn bin(self) -> &'static str {
        match self {
            Self::Player => "concordia-player",
            Self::Server => "concordia-server",
        }
    }

    /// Names its folders under a project's `.concordia`.
    pub(crate) fn short(self) -> &'static str {
        match self {
            Self::Player => "player",
            Self::Server => "server",
        }
    }
}
