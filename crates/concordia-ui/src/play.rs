//! The `ui.interact` system: each tick it lays out the play world's UI for the input viewport
//! with its own fonts and an asset snapshot (loaded when play starts and extended, M21 21.105,
//! by assets named during play, loaded from the session's read handle), then runs [`interact`]
//! and marks the pointer consumed.

use std::collections::BTreeMap;

use concordia_assets::{AssetRef, PlayAssetDb};
use concordia_input::{ActionStates, ConsumedActions, DeviceEvents, InputSampler, TypedText};
use concordia_terra::{FnSystem, Phase, Schedule, SystemCtx, World, system};
use serde_json::Value;

use crate::UiNode;
use crate::assets::{AssetCache, UiAssets};
use crate::fonts::UiFonts;
use crate::interact::{UiInput, interact, sim_viewport};
use crate::layout::compute_layout_seen;
use crate::module::UiLens;
use crate::root::UiRoot;
use crate::scene::UiScene;
use crate::sim_assets::SimAssets;
use crate::style::{UiStyle, UiThemed};
use crate::widgets::{UiImage, UiText};

/// The interaction system's name.
pub const INTERACT: &str = "ui.interact";

/// Loads every asset UI layout can read (themes and their fonts, run and style fonts, measured
/// images) that `world`'s UI components name.
pub fn preload(world: &World, assets: &mut dyn UiAssets) {
    for id in world.entity_ids_sorted() {
        preload_parts(
            UiParts {
                style: world.get::<UiStyle>(id),
                text: world.get::<UiText>(id),
                image: world.get::<UiImage>(id),
                themed: world.get::<UiThemed>(id),
            },
            assets,
        );
    }
}

/// Loads what templates' UI components name (by component name, as `components_json` gives
/// them), so entities spawned from them during play measure as they draw.
pub fn preload_templates<'a>(
    templates: impl IntoIterator<Item = &'a BTreeMap<String, Value>>,
    assets: &mut dyn UiAssets,
) {
    fn part<T: serde::de::DeserializeOwned>(c: &BTreeMap<String, Value>, name: &str) -> Option<T> {
        serde_json::from_value(c.get(name)?.clone()).ok()
    }
    for c in templates {
        let (style, text, image, themed) = (
            part::<UiStyle>(c, "UiStyle"),
            part::<UiText>(c, "UiText"),
            part::<UiImage>(c, "UiImage"),
            part::<UiThemed>(c, "UiThemed"),
        );
        let parts = UiParts {
            style: style.as_ref(),
            text: text.as_ref(),
            image: image.as_ref(),
            themed: themed.as_ref(),
        };
        preload_parts(parts, assets);
    }
}

/// The UI components of one entity or template that name assets.
struct UiParts<'a> {
    style: Option<&'a UiStyle>,
    text: Option<&'a UiText>,
    image: Option<&'a UiImage>,
    themed: Option<&'a UiThemed>,
}

fn preload_parts(parts: UiParts<'_>, assets: &mut dyn UiAssets) {
    let imported = |r: &AssetRef| r.id().is_some();
    let font = |r: &Option<AssetRef>, assets: &mut dyn UiAssets| {
        if let Some(r) = r.as_ref().filter(|r| imported(r)) {
            assets.font(r);
        }
    };
    if let Some(style) = parts.style {
        font(&style.font, assets);
    }
    if let Some(text) = parts.text {
        for run in &text.runs {
            font(&run.font, assets);
        }
    }
    if let Some(image) = parts.image {
        assets.image(&image.image);
    }
    if let Some(themed) = parts.themed
        && let Some(theme) = assets.theme(&themed.theme)
    {
        for class in theme.classes.values() {
            for style in [
                &class.base,
                &class.hover,
                &class.pressed,
                &class.disabled,
                &class.focused,
            ] {
                font(&style.font, assets);
            }
        }
    }
}

/// The phase-end visibility system's name.
pub const VISIBILITY: &str = "ui.visibility";

/// Adds `ui.visibility` after each simulation phase (ADR-0533): a node shown or hidden in a phase
/// raises `UiVisibilityChanged` for the rest of the tick. It looks only when an entity changed.
pub fn add_visibility(schedule: &mut Schedule) {
    let mut since: Option<u64> = None;
    schedule.add_phase_end_system(system(
        VISIBILITY,
        move |world: &mut World, _: &SystemCtx<'_>| {
            if since.is_none_or(|t| ui_changed(world, t)) {
                crate::interact::notify_visibility(world);
            }
            since = Some(world.change_tick());
        },
    ));
}

/// Whether a UI node or root changed, or an entity was despawned, after change tick `tick`.
fn ui_changed(world: &World, tick: u64) -> bool {
    let Some(changes) = world.changes_since(tick) else {
        return true;
    };
    !changes.despawned.is_empty()
        || changes
            .changed
            .iter()
            .any(|id| world.get::<UiNode>(*id).is_some() || world.get::<UiRoot>(*id).is_some())
}

/// Adds `ui.interact` to `PrePhysics` as an input system (its signals reach this tick's
/// processors; ADR-0527): after `input.sample`, before `nav.click` (each when scheduled), with `cache` as its asset snapshot and world roots seen through `lens`.
pub fn add_interact(schedule: &mut Schedule, cache: AssetCache, lens: Option<UiLens>) {
    schedule.add_in(Phase::PrePhysics, interact_system(cache, lens));
}

fn interact_system(
    mut cache: AssetCache,
    lens: Option<UiLens>,
) -> FnSystem<impl FnMut(&mut World, &SystemCtx<'_>) + Send> {
    let mut fonts = UiFonts::new();
    system(INTERACT, move |world: &mut World, _: &SystemCtx<'_>| {
        let Some(states) = world.resource::<ActionStates>().cloned() else {
            return;
        };
        let has_roots = world
            .entity_ids_sorted()
            .iter()
            .any(|id| world.get::<UiRoot>(*id).is_some());
        if !has_roots {
            return;
        }
        let mut input = UiInput::read(&states);
        input.text = world
            .resource::<TypedText>()
            .map(|t| t.0.clone())
            .unwrap_or_default();
        if let Some(events) = world.resource::<DeviceEvents>() {
            let map = world.resource::<InputSampler>().map(InputSampler::map);
            input.read_devices(&events.0, map);
        }
        let scene = UiScene::gather(world);
        let play_db = world.resource::<PlayAssetDb>().cloned();
        let mut assets = SimAssets {
            cache: &mut cache,
            db: play_db.as_ref(),
        };
        let viewport = sim_viewport(&scene, &input);
        let seen = lens.as_ref().and_then(|lens| lens(world, viewport));
        let layout = compute_layout_seen(&scene, &mut fonts, &mut assets, viewport, seen);
        let consumed = interact(world, &scene, &layout, &input);
        crate::geometry::publish_geometry(world, &scene, &layout);
        crate::focus::publish_navigation(world, &scene, &layout);
        if let Some(c) = world.resource_mut::<ConsumedActions>() {
            if consumed.pointer {
                c.consume_pointer();
            }
            if consumed.keys {
                c.consume_keys();
            }
        }
    })
    .after_if_present("input.sample")
    .before_if_present("nav.click")
    .input()
}
