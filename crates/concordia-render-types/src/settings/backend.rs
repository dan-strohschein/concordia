//! `[render] backend`.

use serde::{Deserialize, Serialize};

/// A backend, or `auto` for the platform's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackendChoice {
    /// Metal on macOS, Vulkan elsewhere.
    #[default]
    Auto,
    /// Apple Metal.
    Metal,
    /// Khronos Vulkan.
    Vulkan,
}

impl BackendChoice {
    const ALL: [Self; 3] = [Self::Auto, Self::Metal, Self::Vulkan];

    /// The lowercase name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Metal => "metal",
            Self::Vulkan => "vulkan",
        }
    }
}

impl std::fmt::Display for BackendChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A name that is no backend choice.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown backend {0:?}; expected one of: auto, metal, vulkan")]
pub struct UnknownChoice(pub String);

impl std::str::FromStr for BackendChoice {
    type Err = UnknownChoice;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|c| c.as_str() == name)
            .ok_or_else(|| UnknownChoice(name.to_owned()))
    }
}
