//! Where a shader construct is and what went wrong reading it.

/// A position: the file (an index into the shader's file list), 1-based line and column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct At {
    /// The file's index in [`super::Source::files`] (0: the shader itself).
    pub file: u16,
    /// 1-based line.
    pub line: u32,
    /// 1-based column.
    pub col: u32,
}

/// A problem reading a shader (lexing, preprocessing or parsing), at its position.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("line {}:{}: {message}", at.line, at.col)]
pub struct ShaderProblem {
    /// Where.
    pub at: At,
    /// What's wrong.
    pub message: String,
    /// The construct it is about (`syntax`, or `include` for a file that can't be read).
    pub construct: &'static str,
}

impl ShaderProblem {
    /// A syntax problem at `at`.
    pub fn new(at: At, message: impl Into<String>) -> Self {
        Self {
            at,
            message: message.into(),
            construct: "syntax",
        }
    }

    /// About `construct` instead.
    pub fn about(mut self, construct: &'static str) -> Self {
        self.construct = construct;
        self
    }
}
