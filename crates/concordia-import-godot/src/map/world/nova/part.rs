//! One addon resource being read: typed values with the addon's defaults, the keys read, and
//! reports at its path; what is never read is reported Dropped when it is finished.

use std::collections::BTreeSet;

use concordia_interchange::{ReportCategory, Severity};

use super::super::curve;
use super::super::res::Res;
use super::super::style::linear;
use crate::map::view::MappedNode;

const C: ReportCategory = ReportCategory::Effects;

/// Keys every resource carries that say nothing about the effect.
const BOOKKEEPING: [&str; 4] = [
    "script",
    "resource_local_to_scene",
    "resource_name",
    "resource_path",
];

/// A resource of the addon, its report path and the keys read so far.
pub(super) struct Part<'a> {
    pub res: Res<'a>,
    /// Report path: `system/<emitter>/<part>`.
    pub at: String,
    read: BTreeSet<String>,
}

impl<'a> Part<'a> {
    pub fn new(res: Res<'a>, at: String) -> Self {
        Self {
            res,
            at,
            read: BTreeSet::new(),
        }
    }

    /// The script file's stem (`spawn_burst` for `spawn_burst.gd`), the resource's kind.
    pub fn kind(&self) -> String {
        self.res
            .script_file()
            .map(|f| f.trim_end_matches(".gd").to_owned())
            .unwrap_or_else(|| self.res.type_name.to_owned())
    }

    fn mark(&mut self, key: &str) {
        self.read.insert(key.to_owned());
    }

    pub fn has(&mut self, key: &str) -> bool {
        self.mark(key);
        self.res.get(key).is_some()
    }

    pub fn f(&mut self, key: &str, default: f64) -> f64 {
        self.mark(key);
        self.res.float(key, default)
    }

    pub fn i(&mut self, key: &str, default: i64) -> i64 {
        self.mark(key);
        self.res.int(key, default)
    }

    pub fn b(&mut self, key: &str, default: bool) -> bool {
        self.mark(key);
        self.res.boolean(key, default)
    }

    pub fn v2(&mut self, key: &str, default: [f64; 2]) -> [f64; 2] {
        self.mark(key);
        self.res.vec2(key, default)
    }

    pub fn v3(&mut self, key: &str, default: [f64; 3]) -> [f64; 3] {
        self.mark(key);
        self.res.vec3(key, default)
    }

    /// A colour (nonlinear sRGB in the file) in linear RGBA.
    pub fn color(&mut self, key: &str, default: [f64; 4]) -> [f64; 4] {
        self.mark(key);
        linear(self.res.color(key, default))
    }

    pub fn string(&mut self, key: &str) -> String {
        self.mark(key);
        self.res
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned()
    }

    /// The resource `key` names, read as a part of its own at `<at>/<key>`.
    pub fn sub(&mut self, key: &str) -> Option<Part<'a>> {
        self.mark(key);
        let at = format!("{}/{key}", self.at);
        self.res.sub(key).map(|r| Part::new(r, at))
    }

    /// The resources the array `key` lists, each a part at `<at>/<key>/<index>`.
    pub fn list(&mut self, key: &str) -> Vec<Part<'a>> {
        self.mark(key);
        self.res
            .list(key)
            .into_iter()
            .enumerate()
            .map(|(i, r)| Part::new(r, format!("{}/{key}/{i}", self.at)))
            .collect()
    }

    /// Marks `keys` read: they matter only in modes the resource is not in.
    pub fn consider(&mut self, keys: &[&str]) {
        for key in keys {
            self.mark(key);
        }
    }

    /// The `Curve` `key` names as `(age, value)` keys (empty when unset; Dropped when it
    /// doesn't read).
    pub fn curve(&mut self, key: &str, out: &mut MappedNode) -> Vec<[f64; 2]> {
        self.mark(key);
        if self.res.get(key).is_none() {
            return Vec::new();
        }
        let sampled = match self.res.sub(key) {
            Some(r) => curve::sampled(&r),
            None => Err("the curve does not resolve".to_owned()),
        };
        sampled.unwrap_or_else(|why| {
            self.note(out, Severity::Dropped, key, why);
            Vec::new()
        })
    }

    /// Reports `message` about `key`.
    pub fn note(
        &self,
        out: &mut MappedNode,
        severity: Severity,
        key: &str,
        message: impl Into<String>,
    ) {
        let at = format!("{}/{key}", self.at);
        out.note(severity, C, &at, &format!("{}.{key}", self.kind()), message);
    }

    /// Reports every key set in the file that was never read as Dropped, saying `why`.
    pub fn finish(self, out: &mut MappedNode, why: &str) {
        let unread: Vec<String> = self
            .res
            .properties
            .iter()
            .map(|p| p.key.clone())
            .filter(|k| !self.read.contains(k) && !BOOKKEEPING.contains(&k.as_str()))
            .collect();
        for key in unread {
            self.note(out, Severity::Dropped, &key, why);
        }
    }
}
