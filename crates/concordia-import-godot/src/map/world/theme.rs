//! `Theme` resources → interchange themes: per control type, the colours, font sizes and flat
//! style boxes of each state; other theme items are reported.

use std::collections::BTreeMap;

use concordia_interchange::{
    IxDocument, IxUiStyle, IxUiTheme, IxUiThemeClass, ReportCategory, ReportEntry, Severity,
    SourceRef,
};

use super::res::Res;
use super::style::{linear, overlay, stylebox};
use crate::map::project_mapper::{ProjectMapper, ProjectView};
use crate::map::value::{file_id, number};
use crate::res_path::ResPath;
use crate::text::GodotVariant;

/// Maps every `Theme` `.tres` in the project.
pub(crate) struct Themes;

impl ProjectMapper for Themes {
    fn name(&self) -> &'static str {
        "themes"
    }

    fn map(&self, project: &ProjectView<'_>, doc: &mut IxDocument) {
        for (path, file) in project.ctx.resources {
            if file.header.resource_type.as_deref() != Some("Theme") {
                continue;
            }
            let Some(res) = Res::of_file(project.ctx, path) else {
                continue;
            };
            let mut entries = Vec::new();
            doc.ui_themes.push(theme(path, &res, &mut entries));
            doc.report.entries.extend(entries);
        }
    }
}

/// Which state a theme item styles.
#[derive(Clone, Copy)]
enum State {
    Base,
    Hover,
    Pressed,
    Disabled,
    Focused,
}

fn theme(path: &ResPath, res: &Res<'_>, entries: &mut Vec<ReportEntry>) -> IxUiTheme {
    let id = file_id(path);
    let mut classes: BTreeMap<String, IxUiThemeClass> = BTreeMap::new();
    let mut report = |key: &str, severity: Severity, why: String| {
        entries.push(ReportEntry::new(
            severity,
            ReportCategory::Ui,
            SourceRef {
                file: id.to_string(),
                object: String::new(),
                property_path: key.to_owned(),
            },
            key,
            why,
        ));
    };
    let mut default_size = None;
    for p in res.properties {
        let parts: Vec<&str> = p.key.splitn(3, '/').collect();
        let [class, kind, item] = parts.as_slice() else {
            match p.key.as_str() {
                "default_font_size" => default_size = number(&p.value),
                _ => report(
                    &p.key,
                    Severity::Dropped,
                    "theme-wide settings other than default_font_size have no engine theme field"
                        .to_owned(),
                ),
            }
            continue;
        };
        let entry = classes.entry((*class).to_owned()).or_default();
        if let Err(why) = item_into(res, &p.key, kind, item, &p.value, entry, &mut report) {
            report(&p.key, Severity::Dropped, why);
        }
    }
    if let Some(size) = default_size {
        for class in classes.values_mut() {
            class.base.font_size.get_or_insert(size);
        }
        report(
            "default_font_size",
            Severity::Approximated,
            "the theme's default font size is written into each class that sets none".to_owned(),
        );
    }
    classes.retain(|_, c| *c != IxUiThemeClass::default());
    IxUiTheme {
        id: id.clone(),
        name: stem(path),
        classes,
    }
}

/// One `<Class>/<kind>/<item>` entry into its class; `Err` says why it doesn't map.
fn item_into(
    res: &Res<'_>,
    key: &str,
    kind: &str,
    item: &str,
    value: &GodotVariant,
    class: &mut IxUiThemeClass,
    report: &mut dyn FnMut(&str, Severity, String),
) -> Result<(), String> {
    match kind {
        "colors" => {
            let state = font_color_state(item).ok_or("only font colours map")?;
            let GodotVariant::Color(c) = value else {
                return Err("not a colour".into());
            };
            style(class, state).color = Some(linear(*c));
        }
        "font_sizes" if item == "font_size" => {
            style(class, State::Base).font_size = Some(number(value).ok_or("not a number")?);
        }
        "styles" => {
            let state = box_state(item).ok_or("only a control's state boxes map")?;
            let GodotVariant::Resource(r) = value else {
                return Err("not a style box".into());
            };
            let b = stylebox(&res.follow(r).ok_or("the style box does not resolve")?);
            for (k, why) in b.unmapped {
                report(&format!("{key}/{k}"), Severity::Dropped, why);
            }
            if b.nine_patch.is_some() {
                return Err(
                    "a texture box draws only as a control's own panel; themes hold \
                            colours and flat boxes"
                        .into(),
                );
            }
            overlay(style(class, state), &b.style);
        }
        _ => return Err(format!("{kind}/{item} has no engine theme style")),
    }
    Ok(())
}

fn font_color_state(item: &str) -> Option<State> {
    Some(match item {
        "font_color" => State::Base,
        "font_hover_color" => State::Hover,
        "font_pressed_color" => State::Pressed,
        "font_disabled_color" => State::Disabled,
        "font_focus_color" => State::Focused,
        _ => return None,
    })
}

fn box_state(item: &str) -> Option<State> {
    Some(match item {
        "normal" | "panel" | "background" => State::Base,
        "hover" => State::Hover,
        "pressed" => State::Pressed,
        "disabled" => State::Disabled,
        "focus" => State::Focused,
        _ => return None,
    })
}

fn style(class: &mut IxUiThemeClass, state: State) -> &mut IxUiStyle {
    match state {
        State::Base => &mut class.base,
        State::Hover => &mut class.hover,
        State::Pressed => &mut class.pressed,
        State::Disabled => &mut class.disabled,
        State::Focused => &mut class.focused,
    }
}

/// A file's name without folders or extensions.
pub(crate) fn stem(path: &ResPath) -> String {
    let name = path.relative().rsplit('/').next().unwrap_or_default();
    name.split_once('.').map_or(name, |(s, _)| s).to_owned()
}
