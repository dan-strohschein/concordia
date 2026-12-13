//! The reach guest module (`reach`, M21 21.37): engine features a gameplay script reaches through
//! the SDK, the Unreal way. On its first tick `reach.drive` (on each `reach.Probe`):
//! - projects a point onto the navmesh and finds a path (`ProjectPointToNavigation`,
//!   `FindPathToLocationSynchronously`), and reads the date (`FDateTime::UtcNow`) every tick;
//! - builds a HUD widget tree (`CreateWidget` + `AddToViewport`): a `reach.Hud` screen root with a
//!   `reach.Label` text child and a button child;
//! - sets the probe's camera's vertical field of view to 50° (`SetFieldOfView`);
//! - adds two 10 N·s impulses to `pushed` (they add up), a 600 N force for one step to `forced`,
//!   and makes `ghost` ignore `floor` (`IgnoreActorWhenMoving`).
//!
//! `reach.label` replaces the label's text on its third tick (a typed widget edit) and
//! `reach.hud` removes the whole HUD on its fifth (`RemoveFromParent`).

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_script_guest::ui::{UiButton, UiNode, UiRoot, UiText};
use concordia_script_guest::{
    Module, ModuleDesc, Phase, RunCtx, Widget, describe_type, export_module, processor, value,
};
use serde::{Deserialize, Serialize};

/// What the probe read and which entities it acts on.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "reach.Probe", default)]
pub struct Probe {
    /// Ticks run.
    pub ticks: u32,
    /// The camera whose field of view it sets.
    pub camera: Option<EntityId>,
    /// The body it pushes with two impulses.
    pub pushed: Option<EntityId>,
    /// The body it pushes with a force.
    pub forced: Option<EntityId>,
    /// The body that ignores the floor.
    pub ghost: Option<EntityId>,
    /// The floor.
    pub floor: Option<EntityId>,
    /// The navmesh point found (if any).
    pub projected: Option<Vec3>,
    /// The path's corners.
    pub path: Vec<Vec3>,
    /// The path's length.
    pub path_length: f32,
    /// Whether the path is partial.
    pub partial: bool,
    /// The date each tick, Unix ms (-1: none).
    pub dates: Vec<i64>,
    /// Errors the SDK returned.
    pub errors: Vec<String>,
}

/// The HUD root's marker: ticks seen.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "reach.Hud", default)]
pub struct Hud {
    /// Ticks seen.
    pub ticks: u32,
}

/// The label's marker: ticks seen.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "reach.Label", default)]
pub struct Label {
    /// Ticks seen.
    pub ticks: u32,
}

/// The module.
pub struct Reach;

impl Module for Reach {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "reach".into(),
            version: 1,
            components: vec![
                describe_type::<Probe>(),
                describe_type::<Hud>(),
                describe_type::<Label>(),
            ],
            processors: vec![
                processor("reach.drive", Phase::PrePhysics)
                    .writes::<Probe>()
                    .build(),
                processor("reach.label", Phase::PrePhysics)
                    .writes::<Label>()
                    .build(),
                processor("reach.hud", Phase::PrePhysics)
                    .writes::<Hud>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "reach.drive" => drive(ctx),
            "reach.label" => label(ctx),
            "reach.hud" => hud(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

fn drive(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut probes: Vec<Probe> = ctx.read()?;
    for probe in &mut probes {
        let date = ctx.date_time().map_or(-1, |d| d.unix_ms);
        probe.dates.push(date);
        if probe.ticks == 0 {
            first_tick(ctx, probe);
        }
        probe.ticks += 1;
    }
    ctx.write(&probes)
}

fn first_tick(ctx: &mut RunCtx<'_>, probe: &mut Probe) {
    let mut note = |r: Result<(), String>| {
        if let Err(e) = r {
            probe.errors.push(e);
        }
    };
    match ctx.project_point_to_navigation(Vec3::new(0.0, 1.0, 0.3)) {
        Ok(found) => probe.projected = found,
        Err(e) => note(Err(e)),
    }
    match ctx.find_path(Vec3::new(-5.0, 0.0, 0.0), Vec3::new(5.0, 0.0, 0.0)) {
        Ok(route) => {
            probe.path = route.points;
            probe.path_length = route.length;
            probe.partial = route.partial;
        }
        Err(e) => note(Err(e)),
    }
    note(build_hud(ctx));
    if let Some(camera) = probe.camera {
        note(ctx.set_field_of_view(camera, 50.0));
    }
    if let Some(pushed) = probe.pushed {
        note(ctx.add_impulse(pushed, Vec3::new(0.0, 0.0, 10.0)));
        note(ctx.add_impulse(pushed, Vec3::new(0.0, 0.0, 10.0)));
    }
    if let Some(forced) = probe.forced {
        note(ctx.add_force(forced, Vec3::new(600.0, 0.0, 0.0)));
    }
    if let (Some(ghost), Some(floor)) = (probe.ghost, probe.floor) {
        note(ctx.ignore_when_moving(ghost, floor, true));
    }
}

/// A screen root with a label and a button.
fn build_hud(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let node = UiNode::default();
    let label = Widget::new(&node)?
        .with(&UiText::plain("Score: 0"))?
        .with_value(value(&Label::default())?);
    let button = Widget::new(&node)?
        .with(&UiButton::default())?
        .with(&UiText::plain("Pause"))?;
    let root = UiRoot {
        canvas: [1280.0, 720.0],
        ..UiRoot::default()
    };
    let hud = Widget::root(&root, &node)?
        .with_value(value(&Hud::default())?)
        .child(label)
        .child(button);
    ctx.create_widget(&hud, None).map(drop)
}

fn label(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut labels: Vec<Label> = ctx.read()?;
    let ids = ctx.ids().to_vec();
    for (l, id) in labels.iter_mut().zip(ids) {
        l.ticks += 1;
        if l.ticks == 3 {
            ctx.insert(id, &UiText::plain("Score: 10"))?;
        }
    }
    ctx.write(&labels)
}

fn hud(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut huds: Vec<Hud> = ctx.read()?;
    let ids = ctx.ids().to_vec();
    for (h, id) in huds.iter_mut().zip(ids) {
        h.ticks += 1;
        if h.ticks == 5 {
            ctx.remove_widget(id);
        }
    }
    ctx.write(&huds)
}

export_module!(Reach);
