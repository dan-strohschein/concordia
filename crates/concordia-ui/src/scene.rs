//! A snapshot of a world's UI trees: each `UiRoot` and its `Parent` descendants that carry UI
//! components, siblings in (`order`, id) order, with invalid components reported and dropped.
//! A root named by a `UiTooltip.content` is a tooltip tree (M21 21.109): kept only while its
//! tooltip shows, placed at it and ordered after every other root.

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_scene::builtin::{Activity, Parent, world_transform};
use concordia_terra::{Component, World};

use crate::canvas::UiCanvas;
use crate::controls::{
    UiButton, UiDropdown, UiFocus, UiModal, UiScroll, UiSlider, UiSounds, UiState, UiTabs,
    UiToggle, UiTooltip,
};
use crate::error::UiError;
use crate::node::UiNode;
use crate::root::{RootSpace, UiRoot};
use crate::style::{UiStyle, UiThemed};
use crate::textbox::{UiList, UiSpinBox, UiTextBox};
use crate::widgets::{UiImage, UiNinePatch, UiProgress, UiSeparator, UiText};

/// One widget and its children.
#[derive(Debug, Clone, PartialEq)]
pub struct UiElement {
    /// Its entity.
    pub entity: EntityId,
    /// Its box (the default when absent or invalid).
    pub node: UiNode,
    /// Its inline style.
    pub style: Option<UiStyle>,
    /// Its theme class.
    pub themed: Option<UiThemed>,
    /// A label.
    pub text: Option<UiText>,
    /// A picture.
    pub image: Option<UiImage>,
    /// A nine-patch.
    pub nine: Option<UiNinePatch>,
    /// A progress bar.
    pub progress: Option<UiProgress>,
    /// A separator.
    pub separator: Option<UiSeparator>,
    /// Custom painting.
    pub canvas: Option<UiCanvas>,
    /// What input is doing to it.
    pub state: Option<UiState>,
    /// A button.
    pub button: Option<UiButton>,
    /// A checkbox, switch or toggle button.
    pub toggle: Option<UiToggle>,
    /// A slider.
    pub slider: Option<UiSlider>,
    /// A dropdown.
    pub dropdown: Option<UiDropdown>,
    /// Tabs (its children are the pages).
    pub tabs: Option<UiTabs>,
    /// A tooltip.
    pub tooltip: Option<UiTooltip>,
    /// A scroll container.
    pub scroll: Option<UiScroll>,
    /// Focus order and neighbours.
    pub focus: Option<UiFocus>,
    /// Sounds.
    pub sounds: Option<UiSounds>,
    /// A text box.
    pub text_box: Option<UiTextBox>,
    /// A spin box (with the text box).
    pub spin: Option<UiSpinBox>,
    /// A list (its children are items).
    pub list: Option<UiList>,
    /// A modal box (M21 21.109).
    pub modal: Option<UiModal>,
    /// Children in layout order.
    pub children: Vec<UiElement>,
}

impl UiElement {
    /// Whether it carries any UI component besides `UiNode`.
    pub fn has_widget(&self) -> bool {
        self.style.is_some()
            || self.themed.is_some()
            || self.text.is_some()
            || self.image.is_some()
            || self.nine.is_some()
            || self.progress.is_some()
            || self.separator.is_some()
            || self.canvas.is_some()
            || self.state.is_some()
            || self.is_interactive()
            || self.tooltip.is_some()
            || self.scroll.is_some()
            || self.focus.is_some()
            || self.sounds.is_some()
            || self.modal.is_some()
    }

    /// Whether it takes clicks or keys (button, toggle, slider, dropdown, tabs, text box or
    /// list).
    pub fn is_interactive(&self) -> bool {
        self.button.is_some()
            || self.toggle.is_some()
            || self.slider.is_some()
            || self.dropdown.is_some()
            || self.tabs.is_some()
            || self.text_box.is_some()
            || self.list.is_some()
    }

    /// Whether it is disabled.
    pub fn disabled(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.disabled)
    }

    /// Where its tooltip shows now (the hover point in its root's UI space), when it has waited
    /// out its delay.
    pub fn tip_point(&self) -> Option<[f32; 2]> {
        let (tooltip, state) = (self.tooltip.as_ref()?, self.state.as_ref()?);
        state
            .tip
            .filter(|_| state.hover_ticks >= tooltip.delay_ticks)
    }

    /// Calls `f` on it and every descendant, parents first.
    pub fn walk<'a>(&'a self, f: &mut impl FnMut(&'a UiElement)) {
        f(self);
        for child in &self.children {
            child.walk(f);
        }
    }
}

/// Where a tooltip tree shows (M21 21.109).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TipPlace {
    /// The widget whose tooltip it is.
    pub owner: EntityId,
    /// The hover point in the owner's root UI space.
    pub at: [f32; 2],
}

/// A root and its tree.
#[derive(Debug, Clone, PartialEq)]
pub struct UiTree {
    /// The root's settings.
    pub root: UiRoot,
    /// A world-space root's entity position (parents included).
    pub position: Option<Vec3>,
    /// The root's own element (it spans the UI space).
    pub element: UiElement,
    /// Set for a tooltip tree: whose tooltip it is and where it shows.
    pub tip: Option<TipPlace>,
}

/// Every UI tree in a world, roots by (`z`, id).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UiScene {
    /// The trees.
    pub trees: Vec<UiTree>,
    /// Components that failed their checks (dropped), by entity.
    pub problems: Vec<(EntityId, UiError)>,
    /// Simulated seconds (the world's `SimClock`; 0 without one): UI materials' time.
    pub time: f32,
}

impl UiScene {
    /// Reads every UI tree in `world`.
    pub fn gather(world: &World) -> UiScene {
        let ids = world.entity_ids_sorted();
        let mut children: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
        for &id in &ids {
            if let Some(Parent(parent)) = world.get::<Parent>(id) {
                children.entry(*parent).or_default().push(id);
            }
        }
        let mut gather = Gather {
            world,
            activity: Activity::of(world),
            children,
            seen: BTreeSet::new(),
            problems: Vec::new(),
        };
        let mut trees = Vec::new();
        for &id in &ids {
            let Some(root) = world.get::<UiRoot>(id) else {
                continue;
            };
            if let Err(e) = root.check() {
                gather.problems.push((id, e));
                continue;
            }
            if let Some(element) = gather.element(id, true) {
                let position = match root.space {
                    RootSpace::World { .. } => {
                        world_transform(world, id).map(|m| m.w_axis.truncate())
                    }
                    RootSpace::Screen => None,
                };
                trees.push(UiTree {
                    root: *root,
                    position,
                    element,
                    tip: None,
                });
            }
        }
        place_tips(world, &mut trees);
        trees.sort_by_key(|t| {
            (
                t.tip.is_some(),
                t.root.z,
                t.element.node.order,
                t.element.entity,
            )
        });
        UiScene {
            trees,
            problems: gather.problems,
            time: world
                .resource::<concordia_terra::SimClock>()
                .map_or(0.0, |c| c.time as f32),
        }
    }

    /// Whether there is no UI.
    pub fn is_empty(&self) -> bool {
        self.trees.is_empty()
    }
}

/// Keeps each tooltip tree whose tooltip shows, placed at it, and drops the others.
fn place_tips(world: &World, trees: &mut Vec<UiTree>) {
    let contents: BTreeSet<EntityId> = world
        .iter::<UiTooltip>()
        .filter_map(|(_, t)| t.content)
        .collect();
    if contents.is_empty() {
        return;
    }
    let mut shown: BTreeMap<EntityId, TipPlace> = BTreeMap::new();
    for tree in trees
        .iter()
        .filter(|t| !contents.contains(&t.element.entity))
    {
        tree.element.walk(&mut |el| {
            if let (Some(content), Some(at)) =
                (el.tooltip.as_ref().and_then(|t| t.content), el.tip_point())
            {
                shown.insert(
                    content,
                    TipPlace {
                        owner: el.entity,
                        at,
                    },
                );
            }
        });
    }
    trees.retain_mut(|t| match contents.contains(&t.element.entity) {
        true => {
            t.tip = shown.get(&t.element.entity).copied();
            t.tip.is_some()
        }
        false => true,
    });
}

struct Gather<'w> {
    world: &'w World,
    /// Hidden and inactive entities (and their subtrees) show no UI.
    activity: Activity,
    children: BTreeMap<EntityId, Vec<EntityId>>,
    seen: BTreeSet<EntityId>,
    problems: Vec<(EntityId, UiError)>,
}

impl Gather<'_> {
    /// `id`'s component if it passes `check`; a failure is reported and the component dropped.
    fn checked<C: Component + Clone>(
        &mut self,
        id: EntityId,
        check: impl Fn(&C) -> Result<(), UiError>,
    ) -> Option<C> {
        let c = self.world.get::<C>(id)?;
        match check(c) {
            Ok(()) => Some(c.clone()),
            Err(e) => {
                self.problems.push((id, e));
                None
            }
        }
    }

    fn element(&mut self, id: EntityId, is_root: bool) -> Option<UiElement> {
        if !self.activity.is_drawn(id)
            || !self.seen.insert(id)
            || (!is_root && self.world.get::<UiRoot>(id).is_some())
        {
            return None;
        }
        let present = self.world.get::<UiNode>(id).is_some();
        let node = self.checked::<UiNode>(id, UiNode::check);
        let mut element = UiElement {
            entity: id,
            node: node.unwrap_or_default(),
            style: self.checked(id, UiStyle::check),
            themed: self.checked(id, UiThemed::check),
            text: self.checked(id, UiText::check),
            image: self.checked(id, UiImage::check),
            nine: self.checked(id, UiNinePatch::check),
            progress: self.checked(id, UiProgress::check),
            separator: self.checked(id, UiSeparator::check),
            canvas: self.checked(id, UiCanvas::check),
            state: self.checked(id, UiState::check),
            button: self.checked(id, UiButton::check),
            toggle: self.checked(id, UiToggle::check),
            slider: self.checked(id, UiSlider::check),
            dropdown: self.checked(id, UiDropdown::check),
            tabs: self.checked(id, UiTabs::check),
            tooltip: self.checked(id, UiTooltip::check),
            scroll: self.checked(id, UiScroll::check),
            focus: self.checked(id, UiFocus::check),
            sounds: self.checked(id, UiSounds::check),
            text_box: self.checked(id, UiTextBox::check),
            spin: self.checked(id, UiSpinBox::check),
            list: self.checked(id, UiList::check),
            modal: self.checked(id, UiModal::check),
            children: Vec::new(),
        };
        let any = present || element.has_widget();
        if (!is_root && !any) || !element.node.visible {
            return None;
        }
        let kids = self.children.get(&id).cloned().unwrap_or_default();
        element.children = kids
            .into_iter()
            .filter_map(|k| self.element(k, false))
            .collect();
        element.children.sort_by_key(|c| (c.node.order, c.entity));
        Some(element)
    }
}
