//! `RichTextLabel` BBCode (Godot's documented tags) → styled interchange runs: `[b]`, `[i]`,
//! `[u]`, `[s]`, `[color]`, `[font_size]` and `[url]` style runs, `[center]` centres the label,
//! `[lb]`/`[rb]` are brackets, and the effect tags `[wave]`, `[tornado]`, `[shake]`,
//! `[rainbow]`, `[pulse]` and `[fade]` (with their documented options and defaults) become
//! animated run effects (M21 21.43). Other Godot tags keep their text and are listed as unmapped;
//! anything else in brackets is text, as Godot shows it.

use std::collections::BTreeSet;

use concordia_interchange::{IxUiTextEffect, IxUiTextRun};

use super::style::linear;

/// Godot's tags with no engine text style: their text stays, their effect is dropped.
const UNMAPPED_TAGS: [&str; 18] = [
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
    "hint",
    "table",
    "cell",
    "dropcap",
    "opentype_features",
];

/// Godot's effect tags, mapped onto `IxUiTextEffect`s.
const EFFECT_TAGS: [&str; 6] = ["wave", "tornado", "shake", "rainbow", "pulse", "fade"];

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
    /// Effect tags mapped with Godot's units converted (approximately).
    pub effects: BTreeSet<String>,
}

/// One open tag.
#[derive(Debug, Clone)]
struct Open {
    name: String,
    value: Option<String>,
    /// Space-separated `key=value` options (`[wave amp=50 freq=5]`).
    options: Vec<(String, String)>,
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
        let open = split_tag(tag);
        match open.name.as_str() {
            "lb" => push_text(&mut rich, &stack, "[", &mut inside, &mut outside),
            "rb" => push_text(&mut rich, &stack, "]", &mut inside, &mut outside),
            "b" | "i" | "u" | "s" | "color" | "font_size" | "url" | "center" => {
                stack.push(open);
            }
            n if EFFECT_TAGS.contains(&n) => {
                rich.effects.insert(n.to_owned());
                stack.push(open);
            }
            n if UNMAPPED_TAGS.contains(&n) || OBJECT_TAGS.contains(&n) => {
                rich.unmapped.insert(n.to_owned());
                stack.push(open);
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

/// A tag's name, its `=value` and its space-separated `key=value` options (quotes removed).
fn split_tag(tag: &str) -> Open {
    let unquote = |v: &str| v.trim().trim_matches('"').to_owned();
    let head = tag.split_whitespace().next().unwrap_or(tag);
    let (name, value, rest) = match (head.split_once('='), tag.find(char::is_whitespace)) {
        // `[color=red]`, `[url="a b"]`: the value is the rest of the tag.
        (Some((n, _)), _) if !EFFECT_TAGS.contains(&n.trim().to_ascii_lowercase().as_str()) => {
            let (n, v) = tag.split_once('=').unwrap_or((tag, ""));
            (n, Some(unquote(v)), "")
        }
        (_, Some(at)) => (&tag[..at], None, &tag[at..]),
        (_, None) => (tag, None, ""),
    };
    let options = rest
        .split_whitespace()
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), unquote(v)))
        .collect();
    Open {
        name: name.trim().to_ascii_lowercase(),
        value,
        options,
    }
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
        n if EFFECT_TAGS.contains(&n) => {
            if let Some(effect) = effect(o)
                && run.effects.len() < concordia_script_protocol::ui::MAX_TEXT_EFFECTS
            {
                run.effects.push(effect);
            }
        }
        _ => {}
    }
}

/// A number option, else Godot's documented default.
fn option(o: &Open, key: &str, default: f64) -> f64 {
    o.options
        .iter()
        .find(|(k, _)| k == key)
        .and_then(|(_, v)| v.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}

/// Godot's per-second angular `freq` as hertz.
fn hertz(angular: f64) -> f64 {
    rate(angular / std::f64::consts::TAU)
}

fn rate(v: f64) -> f64 {
    v.abs()
        .min(f64::from(concordia_script_protocol::ui::MAX_EFFECT_RATE))
}

fn pixels(v: f64) -> f64 {
    v.abs()
        .min(f64::from(concordia_script_protocol::ui::MAX_EFFECT_OFFSET))
}

/// Pixels along the line per cycle (one cycle per this many pixels when Godot's spatial
/// frequency is 1).
const CYCLE_PX: f64 = 100.0;

/// An effect tag as an interchange effect, converting Godot's units: `[wave]`'s `amp` is about
/// ten times its offset in pixels and its `freq` (like `[tornado]`'s) is angular; `[rainbow]`'s
/// `freq` is spatial (cycles per [`CYCLE_PX`]) and its `speed` temporal (hertz); `[pulse]`'s
/// `ease` is dropped; `connected` is ignored (glyphs always move one by one).
fn effect(o: &Open) -> Option<IxUiTextEffect> {
    let wavelength = |freq: f64| (CYCLE_PX / freq.abs().max(1e-3)).clamp(1.0, 1e6);
    Some(match o.name.as_str() {
        "wave" => IxUiTextEffect::Wave {
            amplitude: pixels(option(o, "amp", 50.0) / 10.0),
            frequency: hertz(option(o, "freq", 5.0)),
            wavelength: CYCLE_PX,
        },
        "tornado" => IxUiTextEffect::Tornado {
            radius: pixels(option(o, "radius", 10.0)),
            frequency: hertz(option(o, "freq", 1.0)),
            wavelength: CYCLE_PX,
        },
        "shake" => IxUiTextEffect::Shake {
            level: pixels(option(o, "level", 5.0) / 2.0),
            rate: rate(option(o, "rate", 20.0)),
        },
        "rainbow" => IxUiTextEffect::Rainbow {
            frequency: rate(option(o, "speed", 1.0)),
            wavelength: wavelength(option(o, "freq", 1.0)),
            saturation: option(o, "sat", 0.8).clamp(0.0, 1.0),
            value: option(o, "val", 0.8).clamp(0.0, 1.0),
        },
        "pulse" => IxUiTextEffect::Pulse {
            frequency: rate(option(o, "freq", 1.0)),
            color: o
                .options
                .iter()
                .find(|(k, _)| k == "color")
                .and_then(|(_, v)| color(v))
                .unwrap_or_else(|| linear([1.0, 1.0, 1.0, 0.25])),
        },
        "fade" => IxUiTextEffect::Fade {
            start: option(o, "start", 4.0).clamp(0.0, f64::from(u32::MAX)) as u32,
            length: option(o, "length", 14.0).clamp(1.0, f64::from(u32::MAX)) as u32,
        },
        _ => return None,
    })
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
