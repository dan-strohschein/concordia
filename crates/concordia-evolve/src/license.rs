//! Plugin licences: SPDX expressions checked against the engine's permissive policy (ADR-0022).

use std::fmt;
use std::str::FromStr;

use crate::PluginId;

/// The licences a plugin may use without an override: `deny.toml`'s `[licenses] allow`
/// (a test keeps the two equal).
pub const ALLOWED_LICENSES: &[&str] = &[
    "MIT",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "Unicode-3.0",
    "CC0-1.0",
    "BSL-1.0",
    "MIT-0",
];

/// A parsed SPDX licence expression (`OR`, `AND`, `WITH` and parentheses).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LicenseExpr {
    text: String,
    tree: Node,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    License {
        id: String,
        exception: Option<String>,
    },
    And(Vec<Node>),
    Or(Vec<Node>),
}

impl LicenseExpr {
    /// Whether the expression is satisfiable with allowed licences only: `OR` needs one side,
    /// `AND` every side, and `X WITH E` passes if `X WITH E` or `X` is allowed.
    pub fn is_permissive(&self) -> bool {
        allowed(&self.tree)
    }
}

fn allowed(node: &Node) -> bool {
    match node {
        Node::License { id, exception } => {
            let with = exception.as_ref().map(|e| format!("{id} WITH {e}"));
            ALLOWED_LICENSES
                .iter()
                .any(|a| *a == id || Some(*a) == with.as_deref())
        }
        Node::And(parts) => parts.iter().all(allowed),
        Node::Or(parts) => parts.iter().any(allowed),
    }
}

impl fmt::Display for LicenseExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl FromStr for LicenseExpr {
    type Err = LicenseError;

    fn from_str(text: &str) -> Result<Self, LicenseError> {
        let bad = |reason: &'static str| LicenseError::Parse {
            text: text.to_owned(),
            reason,
        };
        let tokens = tokenize(text);
        let mut parser = Parser {
            tokens: &tokens,
            at: 0,
        };
        let tree = parser.or().map_err(bad)?;
        if parser.at != tokens.len() {
            return Err(bad("unexpected text after the expression"));
        }
        Ok(Self {
            text: text.to_owned(),
            tree,
        })
    }
}

impl TryFrom<String> for LicenseExpr {
    type Error = LicenseError;

    fn try_from(text: String) -> Result<Self, LicenseError> {
        text.parse()
    }
}

impl From<LicenseExpr> for String {
    fn from(expr: LicenseExpr) -> String {
        expr.text
    }
}

fn tokenize(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() || c == '(' || c == ')' {
            if let Some(s) = start.take() {
                tokens.push(&text[s..i]);
            }
            if c == '(' || c == ')' {
                tokens.push(&text[i..i + 1]);
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        tokens.push(&text[s..]);
    }
    tokens
}

struct Parser<'a> {
    tokens: &'a [&'a str],
    at: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a str> {
        self.tokens.get(self.at).copied()
    }

    fn next(&mut self) -> Option<&'a str> {
        let token = self.peek();
        self.at += usize::from(token.is_some());
        token
    }

    fn or(&mut self) -> Result<Node, &'static str> {
        self.joined("OR", Self::and, Node::Or)
    }

    fn and(&mut self) -> Result<Node, &'static str> {
        self.joined("AND", Self::atom, Node::And)
    }

    fn joined(
        &mut self,
        op: &str,
        part: fn(&mut Self) -> Result<Node, &'static str>,
        wrap: fn(Vec<Node>) -> Node,
    ) -> Result<Node, &'static str> {
        let mut parts = vec![part(self)?];
        while self.peek() == Some(op) {
            self.next();
            parts.push(part(self)?);
        }
        Ok(if parts.len() == 1 {
            parts.remove(0)
        } else {
            wrap(parts)
        })
    }

    fn atom(&mut self) -> Result<Node, &'static str> {
        match self.next() {
            None => Err("a licence identifier is missing"),
            Some("(") => {
                let inner = self.or()?;
                match self.next() {
                    Some(")") => Ok(inner),
                    _ => Err("a '(' is not closed"),
                }
            }
            Some(token) if is_identifier(token) => {
                let id = token.to_owned();
                let exception = if self.peek() == Some("WITH") {
                    self.next();
                    match self.next() {
                        Some(e) if is_identifier(e) => Some(e.to_owned()),
                        _ => return Err("WITH needs an exception identifier"),
                    }
                } else {
                    None
                };
                Ok(Node::License { id, exception })
            }
            Some(_) => Err("expected a licence identifier"),
        }
    }
}

fn is_identifier(token: &str) -> bool {
    !matches!(token, "AND" | "OR" | "WITH" | "(" | ")")
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-.+:".contains(c))
}

/// The outcome of a licence check that passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LicenseVerdict {
    /// Within the permissive policy.
    Permissive,
    /// Outside it, but the project overrides it (recorded in the lock).
    Overridden {
        /// The project's reason.
        reason: String,
    },
}

/// A licence problem.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LicenseError {
    /// Not an SPDX expression.
    #[error("license {text:?} is not an SPDX expression: {reason}")]
    Parse {
        /// The text.
        text: String,
        /// Why.
        reason: &'static str,
    },
    /// Outside the permissive policy, with no override.
    #[error(
        "{id} is licensed {license}, which is outside the engine's permissive policy (deny.toml, \
         ADR-0022); to use it anyway, set license_override = \"<reason>\" on \"{id}\" in \
         concordia.toml [plugins]"
    )]
    NotPermissive {
        /// The plugin.
        id: PluginId,
        /// Its licence.
        license: String,
    },
    /// An override without a reason.
    #[error("{id}: license_override needs a reason, not a blank string")]
    BlankOverride {
        /// The plugin.
        id: PluginId,
    },
}

/// Checks `license` for plugin `id`, honouring the project's `license_override` reason.
pub fn check_license(
    id: &PluginId,
    license: &LicenseExpr,
    license_override: Option<&str>,
) -> Result<LicenseVerdict, LicenseError> {
    if license.is_permissive() {
        return Ok(LicenseVerdict::Permissive);
    }
    match license_override {
        Some(reason) if reason.trim().is_empty() => {
            Err(LicenseError::BlankOverride { id: id.clone() })
        }
        Some(reason) => Ok(LicenseVerdict::Overridden {
            reason: reason.to_owned(),
        }),
        None => Err(LicenseError::NotPermissive {
            id: id.clone(),
            license: license.to_string(),
        }),
    }
}
