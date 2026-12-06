//! The per-plugin capability gate on `api-invoke` (shared by both shapes).

/// A method-name pattern: `*` matches any run of characters.
#[derive(Debug, Clone)]
pub struct Glob(String);

impl Glob {
    /// A glob from its text.
    pub fn new(pattern: &str) -> Self {
        Self(pattern.to_owned())
    }

    /// True if `name` matches.
    pub fn matches(&self, name: &str) -> bool {
        wildcard(self.0.as_bytes(), name.as_bytes())
    }
}

/// Iterative `*` matching with single-star backtracking.
fn wildcard(p: &[u8], s: &[u8]) -> bool {
    let (mut pi, mut si, mut star, mut mark) = (0, 0, None, 0);
    while si < s.len() {
        if pi < p.len() && p[pi] != b'*' && p[pi] == s[si] {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if let Some(st) = star {
            pi = st + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == b'*')
}

/// A plugin's grants for the Engine API.
#[derive(Debug, Clone)]
pub enum Gate {
    /// No gate (the baseline).
    Open,
    /// Boolean grants: all reads, all mutations.
    Boolean { read: bool, mutate: bool },
    /// Scoped grants: method globs per class.
    Scoped { read: Vec<Glob>, mutate: Vec<Glob> },
}

/// True if `method` mutates (its verb is not a read verb).
pub fn mutates(method: &str) -> bool {
    let verb = method.rsplit('.').next().unwrap_or(method);
    !matches!(
        verb,
        "get" | "list" | "info" | "read" | "query" | "stats" | "text" | "check"
    )
}

impl Gate {
    /// Ok if `plugin` may call `method`; otherwise the denial with its grant line.
    pub fn check(&self, plugin: &str, method: &str) -> Result<(), String> {
        let mutate = mutates(method);
        let class = if mutate { "api.mutate" } else { "api.read" };
        let (allowed, grant) = match self {
            Gate::Open => return Ok(()),
            Gate::Boolean { read, mutate: m } => {
                (if mutate { *m } else { *read }, class.to_owned())
            }
            Gate::Scoped { read, mutate: m } => {
                let globs = if mutate { m } else { read };
                (
                    globs.iter().any(|g| g.matches(method)),
                    format!("{class}={method}"),
                )
            }
        };
        if allowed {
            Ok(())
        } else {
            Err(format!(
                "-32020 CapabilityDenied: plugin `{plugin}` may not call `{method}` (needs {class}); \
                 suggestion: concordia plugin grant {plugin} {grant}"
            ))
        }
    }
}
