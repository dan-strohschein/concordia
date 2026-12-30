//! Writes a changed document over its own text: comments, order and layout stay where nothing
//! changed.

use std::ops::Range;

use concordia_reflect::{FieldInfo, Reflect, Shape, TypeInfo, VariantShape};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::document::{read_document, write_document};
use crate::error::SceneError;
use crate::syntax::{Body, Kind, Node, Tok, lex, parse};
use crate::write::{INDENT, one_value, quote};

/// The longest line a new value goes on whole.
const WIDTH: usize = 100;
/// The most changes made in place before the document is written afresh.
const MOST_CHANGES: usize = 1000;

/// [`write_document`] over `was`, the document's text now: what `value` leaves as it is keeps its
/// text, comments and place. A setting taken out takes the comment on its own line with it.
/// Written afresh when `was` can't be read or changed in place.
pub fn write_document_over<T>(was: &str, value: &T) -> Result<String, SceneError>
where
    T: Reflect + Serialize + DeserializeOwned,
{
    // It also refuses what no document may hold.
    let afresh = write_document(value)?;
    let changed = serde_json::to_value(value).ok();
    let over = changed.and_then(|goal| change_all::<T>(was, &goal));
    Ok(over.unwrap_or(afresh))
}

/// `text` changed until it reads as `goal`, one change at a time.
fn change_all<T>(text: &str, goal: &Value) -> Option<String>
where
    T: Reflect + Serialize + DeserializeOwned,
{
    let mut text = text.to_owned();
    for _ in 0..MOST_CHANGES {
        let now = serde_json::to_value(read_document::<T>(&text).ok()?).ok()?;
        if now == *goal {
            return Some(text);
        }
        let root = parse(&text).ok()?;
        let (range, new) = Differ { text: &text }.value(&root, &now, goal, T::type_info())?;
        text.replace_range(range, &new);
    }
    None
}

/// Bytes, and what takes their place.
type Patch = (Range<usize>, String);

/// A named entry of a struct or map.
struct Entry<'a> {
    name: &'a str,
    start: usize,
    value: &'a Node,
}

/// Finds the first difference between a text's value and its goal.
struct Differ<'a> {
    text: &'a str,
}

impl Differ<'_> {
    fn value(&self, node: &Node, now: &Value, goal: &Value, info: &TypeInfo) -> Option<Patch> {
        if now == goal {
            return None;
        }
        self.inside(node, now, goal, info)
            .or_else(|| Some((node.span.clone(), self.fitting(node.span.start, goal, info))))
    }

    /// The first difference within `node`, if only what it holds differs.
    fn inside(&self, node: &Node, now: &Value, goal: &Value, info: &TypeInfo) -> Option<Patch> {
        match (&info.shape, &node.kind) {
            (Shape::Struct { fields, .. }, kind) => self.fields(node, kind, now, goal, fields),
            (Shape::Map { value }, Kind::Map(entries)) => {
                let entries = entries.iter().map(|(key, value)| {
                    let Kind::Str(name) = &key.kind else {
                        return None;
                    };
                    Some(Entry {
                        name,
                        start: key.span.start,
                        value,
                    })
                });
                let entries: Option<Vec<_>> = entries.collect();
                self.entries(node, &entries?, now, goal, |_| Some(value.info()), quote)
            }
            (Shape::Option(inner), kind) if !now.is_null() && !goal.is_null() => match kind {
                Kind::Call {
                    name: Some(name),
                    body: Body::Items(items),
                } if name == "Some" && items.len() == 1 => {
                    self.value(&items[0], now, goal, inner.info())
                }
                _ => self.value(node, now, goal, inner.info()),
            },
            (Shape::List(elem), Kind::List(items)) => {
                let (now, goal) = (now.as_array()?, goal.as_array()?);
                let same = items.len() == now.len() && now.len() == goal.len();
                let pairs = items.iter().zip(now.iter().zip(goal));
                same.then_some(pairs)?
                    .find_map(|(item, (now, goal))| self.value(item, now, goal, elem.info()))
            }
            (Shape::Enum { variants }, kind) => {
                let (name, now) = now.as_object()?.iter().next()?;
                let goal = goal.as_object()?.get(name)?;
                let variant = variants.iter().find(|v| v.name == name)?;
                match (&variant.shape, kind) {
                    (VariantShape::Struct(fields), kind) => {
                        self.fields(node, kind, now, goal, fields)
                    }
                    (
                        VariantShape::Newtype(inner),
                        Kind::Call {
                            body: Body::Items(items),
                            ..
                        },
                    ) if items.len() == 1 => self.value(&items[0], now, goal, inner.info()),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn fields(
        &self,
        node: &Node,
        kind: &Kind,
        now: &Value,
        goal: &Value,
        fields: &[FieldInfo],
    ) -> Option<Patch> {
        let Kind::Call {
            body: Body::Fields(entries),
            ..
        } = kind
        else {
            return None;
        };
        let entries: Vec<_> = entries
            .iter()
            .map(|f| Entry {
                name: &f.name,
                start: f.start,
                value: &f.value,
            })
            .collect();
        let info = |name: &str| fields.iter().find(|f| f.name == name).map(|f| f.ty.info());
        self.entries(node, &entries, now, goal, info, str::to_owned)
    }

    fn entries(
        &self,
        node: &Node,
        entries: &[Entry],
        now: &Value,
        goal: &Value,
        info: impl Fn(&str) -> Option<&'static TypeInfo>,
        written: impl Fn(&str) -> String,
    ) -> Option<Patch> {
        let (now, goal) = (now.as_object()?, goal.as_object()?);
        for (i, entry) in entries.iter().enumerate() {
            match (now.get(entry.name), goal.get(entry.name)) {
                (_, None) if entries.len() == 1 && goal.is_empty() => return None,
                (_, None) => return Some(self.without(entries, i)),
                (Some(was), Some(new)) if was != new => {
                    return self.value(entry.value, was, new, info(entry.name)?);
                }
                _ => {}
            }
        }
        let missing = |(name, new): &(&String, &Value)| now.get(*name) != Some(new);
        let (name, new) = goal.iter().find(missing)?;
        let last = entries.last()?;
        let whole = |at: usize| {
            let key = written(name);
            let value = self.fitting(at, new, info(name)?);
            Some(format!("{key}: {value}"))
        };
        let end = last.value.span.end;
        let comma = self.comma_after(end);
        let after = comma.unwrap_or(end);
        // On a line of its own, where the entries have theirs.
        if self.starts_line(last.start) {
            let line = self.line_end(after);
            let pad = &self.text[self.line_start(last.start)..last.start];
            let closed_here = node.span.end <= line;
            let at = if closed_here { after } else { line };
            let between = &self.text[after..at];
            let entry = whole(last.start)?;
            return Some((end..at, format!(",{between}\n{pad}{entry},")));
        }
        Some((end..end, format!(", {}", whole(last.start)?)))
    }

    /// Takes the entry at `i` out.
    fn without(&self, entries: &[Entry], i: usize) -> Patch {
        let entry = &entries[i];
        let end = entry.value.span.end;
        let end = self.comma_after(end).unwrap_or(end);
        let line = self.line_end(end);
        let next = entries.get(i + 1).map(|e| e.start);
        // The lines it has to itself go whole.
        let alone = self.starts_line(entry.start) && self.only_comment(end..line);
        if alone && next.is_none_or(|n| n > line) {
            let line = (line + 1).min(self.text.len());
            return (self.line_start(entry.start)..line, String::new());
        }
        match (next, i.checked_sub(1)) {
            (Some(next), _) => (entry.start..next, String::new()),
            (None, Some(before)) => {
                let from = entries[before].value.span.end;
                (from..entry.value.span.end, String::new())
            }
            (None, None) => (entry.start..end, String::new()),
        }
    }

    /// `value` as text at byte `at`: on one line if it fits.
    fn fitting(&self, at: usize, value: &Value, info: &TypeInfo) -> String {
        let start = self.line_start(at);
        let line = &self.text[start..at];
        let spaces = line.len() - line.trim_start().len();
        let bare = !self.text.contains("Some(");
        let lines = one_value(value, info, spaces / INDENT.len(), bare);
        let flat = one_line(&lines);
        match line.chars().count() + flat.chars().count() <= WIDTH {
            true => flat,
            false => lines,
        }
    }

    /// Where the comma right after byte `end` ends.
    fn comma_after(&self, end: usize) -> Option<usize> {
        let toks = lex(self.text).ok()?;
        let (tok, _, span) = toks.into_iter().find(|t| t.2.start >= end)?;
        (tok == Tok::Comma).then_some(span.end)
    }

    fn line_start(&self, at: usize) -> usize {
        self.text[..at].rfind('\n').map_or(0, |i| i + 1)
    }

    /// Where the line's text ends, before its line break.
    fn line_end(&self, at: usize) -> usize {
        self.text[at..]
            .find('\n')
            .map_or(self.text.len(), |i| at + i)
    }

    fn starts_line(&self, at: usize) -> bool {
        self.text[self.line_start(at)..at].trim().is_empty()
    }

    fn only_comment(&self, range: Range<usize>) -> bool {
        let rest = self.text[range].trim();
        rest.is_empty() || rest.starts_with("//")
    }
}

/// Canonical text on one line (`{ "a": (x: 1) }`).
fn one_line(lines: &str) -> String {
    let mut out = String::new();
    // The writer escapes line breaks in text, so each one here is layout.
    for line in lines.lines().map(str::trim) {
        if line.starts_with([')', ']', '}']) {
            if out.ends_with(", ") {
                out.truncate(out.len() - 2);
            }
            if line.starts_with('}') {
                out.push(' ');
            }
        }
        out.push_str(line);
        if line.ends_with([',', '{']) {
            out.push(' ');
        }
    }
    out.trim_end().to_owned()
}
