//! What's wrong with a shader graph, located at a node's pin or a drive.

/// A shader graph problem.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}: {message}", self.pointer())]
pub struct ShaderError {
    /// The node at fault.
    pub node: Option<String>,
    /// Its pin.
    pub pin: Option<String>,
    /// The drive at fault (`<node>.<field>`).
    pub drive: Option<String>,
    /// What's wrong.
    pub message: String,
}

impl ShaderError {
    /// A problem at `node`'s `pin` (or the node).
    pub fn at(node: &str, pin: Option<&str>, message: impl Into<String>) -> Self {
        Self {
            node: Some(node.to_owned()),
            pin: pin.map(str::to_owned),
            drive: None,
            message: message.into(),
        }
    }

    /// A problem with the drive of `target`.
    pub fn drive(target: &str, message: impl Into<String>) -> Self {
        Self {
            node: None,
            pin: None,
            drive: Some(target.to_owned()),
            message: message.into(),
        }
    }

    /// Where, as a field path: `shader.nodes.<node>.<pin>` or `shader.drives.<target>`.
    pub fn pointer(&self) -> String {
        match (&self.node, &self.pin, &self.drive) {
            (Some(n), Some(p), _) => format!("shader.nodes.{n}.{p}"),
            (Some(n), None, _) => format!("shader.nodes.{n}"),
            (None, _, Some(d)) => format!("shader.drives.{d}"),
            _ => "shader".to_owned(),
        }
    }
}
