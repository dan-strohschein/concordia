//! `RichTextLabel` BBCode (Godot's documented tags) → styled interchange runs: `[b]`, `[i]`,
//! `[u]`, `[s]`, `[color]`, `[font_size]` and `[url]` style runs, `[center]` centres the label,
//! `[lb]`/`[rb]` are brackets. Other Godot tags keep their text and are listed as unmapped;
//! anything else in brackets is text, as Godot shows it.

use std::collections::BTreeSet;

use concordia_interchange::IxUiTextRun;

use super::style::linear;

/// Godot's tags with no engine text style: their text stays, their effect is dropped.
const UNMAPPED_TAGS: [&str; 24] = [
    "left",
    "right",
    "fill",
    "indent",
    "ul",
    "ol",
    "p",
    "code",
    "font",
    "outline_size",
    "outline_color",
    "bgcolor",
    "fgcolor",
    "wave",
    "tornado",
    "shake",
    "fade",
    "rainbow",
    "pulse",
    "hint",
    "table",
    "cell",
    "dropcap",
    "opentype_features",
];

/// Tags Godot draws as an image or object (no text to keep).
const OBJECT_TAGS: [&str; 1] = ["img"];

/// The parsed text.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Rich {
    /// Styled runs, adjacent equal styles merged.
    pub runs: Vec<IxUiTextRun>,
    /// Some text is inside `[center]`.
    pub centered: bool,
    /// Some visible text is outside `[center]` while other text is inside.
    pub partly_centered: bool,
    /// Godot tags whose effect is dropped, and colours that don't parse.
    pub unmapped: BTreeSet<String>,
}

/// One open tag.
#[derive(Debug, Clone)]
struct Open {
    name: String,
    value: Option<String>,
}

/// Parses BBCode `text` into runs.
pub(crate) fn parse(text: &str) -> Rich {
    let mut rich = Rich::default();
    let mut stack: Vec<Open> = Vec::new();
    let (mut inside, mut outside) = (false, false);
    let mut rest = text;
    while !rest.is_empty() {
        let (literal, tag, after) = next_tag(rest);
        push_text(&mut rich, &stack, literal, &mut inside, &mut outside);
        rest = after;
        let Some(tag) = tag else {
            continue;
        };
        if let Some(name) = tag.strip_prefix('/') {
            close(&mut stack, name.trim());
            continue;
        }
        let (name, value) = split_tag(tag);
        match name.as_str() {
            "lb" => push_text(&mut rich, &stack, "[", &mut inside, &mut outside),
            "rb" => push_text(&mut rich, &stack, "]", &mut inside, &mut outside),
            "b" | "i" | "u" | "s" | "color" | "font_size" | "url" | "center" => {
                stack.push(Open { name, value });
            }
            n if UNMAPPED_TAGS.contains(&n) || OBJECT_TAGS.contains(&n) => {
                rich.unmapped.insert(n.to_owned());
                stack.push(Open { name, value });
            }
            _ => push_text(
                &mut rich,
                &stack,
                &format!("[{tag}]"),
                &mut inside,
                &mut outside,
            ),
        }
    }
    rich.centered = inside;
    rich.partly_centered = inside && outside;
    rich
}

/// The text before the next well-formed `[tag]`, the tag's inside, and what follows it.
fn next_tag(s: &str) -> (&str, Option<&str>, &str) {
    let Some(open) = s.find('[') else {
        return (s, None, "");
    };
    let after = &s[open + 1..];
    match after.find(']') {
        Some(end) if !after[..end].contains('[') && end > 0 => {
            (&s[..open], Some(&after[..end]), &after[end + 1..])
        }
        _ => (&s[..open + 1], None, after),
    }
}

/// A tag's name and `=value` (quotes removed).
fn split_tag(tag: &str) -> (String, Option<String>) {
    let (name, value) = match tag.split_once('=') {
        Some((n, v)) => (n, Some(v.trim().trim_matches('"').to_owned())),
        None => (tag.split_whitespace().next().unwrap_or(tag), None),
    };
    (name.trim().to_ascii_lowercase(), value)
}

/// Closes the innermost open tag named `name` (and any opened inside it).
fn close(stack: &mut Vec<Open>, name: &str) {
    let name = name.to_ascii_lowercase();
    if let Some(i) = stack.iter().rposition(|o| o.name == name) {
        stack.truncate(i);
    }
}

/// Appends `text` with the style the open tags give it.
fn push_text(rich: &mut Rich, stack: &[Open], text: &str, inside: &mut bool, outside: &mut bool) {
    if text.is_empty() || stack.iter().any(|o| OBJECT_TAGS.contains(&o.name.as_str())) {
        return;
    }
    let centred = stack.iter().any(|o| o.name == "center");
    if !text.trim().is_empty() {
        *inside |= centred;
        *outside |= !centred;
    }
    let mut run = IxUiTextRun::default();
    for o in stack {
        style(&mut run, o, &mut rich.unmapped);
    }
    match rich.runs.last_mut() {
        Some(last) if same_style(last, &run) => last.text.push_str(text),
        _ => {
            run.text = text.to_owned();
            rich.runs.push(run);
        }
    }
}

/// Applies one open tag to a run.
fn style(run: &mut IxUiTextRun, o: &Open, unmapped: &mut BTreeSet<String>) {
    match o.name.as_str() {
        "b" => run.bold = true,
        "i" => run.italic = true,
        "u" => run.underline = true,
        "s" => run.strikethrough = true,
        "color" => match o.value.as_deref().and_then(color) {
            Some(c) => run.color = Some(c),
            None => {
                unmapped.insert(format!("color={}", o.value.as_deref().unwrap_or_default()));
            }
        },
        "font_size" => match o.value.as_deref().and_then(|v| v.parse::<f64>().ok()) {
            Some(size) if size.is_finite() && size > 0.0 => run.size = Some(size),
            _ => {
                unmapped.insert(format!(
                    "font_size={}",
                    o.value.as_deref().unwrap_or_default()
                ));
            }
        },
        "url" => run.link = Some(o.value.clone().unwrap_or_default()),
        _ => {}
    }
}

fn same_style(a: &IxUiTextRun, b: &IxUiTextRun) -> bool {
    let strip = |r: &IxUiTextRun| IxUiTextRun {
        text: String::new(),
        ..r.clone()
    };
    strip(a) == strip(b)
}

/// A BBCode colour (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, the hash optional, or a basic
/// Godot colour name) as linear RGBA.
pub(crate) fn color(v: &str) -> Option<[f64; 4]> {
    let v = v.trim();
    named(v)
        .or_else(|| hex(v.strip_prefix('#').unwrap_or(v)))
        .map(linear)
}

fn hex(h: &str) -> Option<[f64; 4]> {
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize, n: usize| -> Option<f64> {
        let x = u8::from_str_radix(h.get(i..i + n)?, 16).ok()?;
        Some(match n {
            1 => f64::from(x * 17) / 255.0,
            _ => f64::from(x) / 255.0,
        })
    };
    let channels = |n: usize, count: usize| -> Option<Vec<f64>> {
        (0..count).map(|k| digit(k * n, n)).collect()
    };
    let c = match h.len() {
        3 | 4 => channels(1, h.len())?,
        6 | 8 => channels(2, h.len() / 2)?,
        _ => return None,
    };
    Some([c[0], c[1], c[2], c.get(3).copied().unwrap_or(1.0)])
}

/// Godot's basic colour names (sRGB).
fn named(name: &str) -> Option<[f64; 4]> {
    let rgb: [f64; 3] = match name.to_ascii_lowercase().as_str() {
        "black" => [0.0, 0.0, 0.0],
        "white" => [1.0, 1.0, 1.0],
        "red" => [1.0, 0.0, 0.0],
        "green" => [0.0, 1.0, 0.0],
        "blue" => [0.0, 0.0, 1.0],
        "yellow" => [1.0, 1.0, 0.0],
        "cyan" | "aqua" => [0.0, 1.0, 1.0],
        "magenta" | "fuchsia" => [1.0, 0.0, 1.0],
        "gray" | "grey" => [0.745, 0.745, 0.745],
        "orange" => [1.0, 0.647, 0.0],
        "purple" => [0.627, 0.125, 0.941],
        "pink" => [1.0, 0.753, 0.796],
        "gold" => [1.0, 0.843, 0.0],
        "lime" => [0.0, 1.0, 0.0],
        "transparent" => return Some([1.0, 1.0, 1.0, 0.0]),
        _ => return None,
    };
    Some([rgb[0], rgb[1], rgb[2], 1.0])
}
