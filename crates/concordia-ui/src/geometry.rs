//! Publishes each laid-out widget's [`UiGeometry`] for gameplay (M21 21.43; Unreal's cached
//! geometry, Godot's `Control.size` / `get_rect` / `global_position`).

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_script_protocol::ui::UiGeometry;
use concordia_terra::World;

use crate::geom::Rect;
use crate::layout::UiLayout;
use crate::root::CanvasMap;
use crate::scene::{UiElement, UiScene};

/// Every laid-out node's geometry, by entity.
pub fn geometries(scene: &UiScene, layout: &UiLayout) -> BTreeMap<EntityId, UiGeometry> {
    let maps: BTreeMap<EntityId, CanvasMap> =
        layout.roots.iter().map(|r| (r.entity, r.map)).collect();
    let mut out = BTreeMap::new();
    for tree in &scene.trees {
        collect(&tree.element, None, layout, &maps, &mut out);
    }
    out
}

fn collect(
    el: &UiElement,
    parent: Option<Rect>,
    layout: &UiLayout,
    maps: &BTreeMap<EntityId, CanvasMap>,
    out: &mut BTreeMap<EntityId, UiGeometry>,
) {
    let Some(node) = layout.nodes.get(&el.entity) else {
        return;
    };
    let Some(map) = maps.get(&node.root) else {
        return;
    };
    let origin = parent.map_or([0.0; 2], |p| [p.x, p.y]);
    let r = node.rect;
    let [vx, vy] = map.apply([r.x, r.y]);
    out.insert(
        el.entity,
        UiGeometry {
            local: Rect::new(r.x - origin[0], r.y - origin[1], r.w, r.h),
            canvas: r,
            content: node.content,
            viewport: Rect::new(vx, vy, r.w * map.scale[0], r.h * map.scale[1]),
        },
    );
    for child in &el.children {
        collect(child, Some(r), layout, maps, out);
    }
}

/// Writes each laid-out node's geometry onto its entity where it changed (simulation state).
pub fn publish_geometry(world: &mut World, scene: &UiScene, layout: &UiLayout) {
    for (entity, geometry) in geometries(scene, layout) {
        match world.get_mut::<UiGeometry>(entity) {
            Some(old) if *old == geometry => {}
            Some(old) => *old = geometry,
            None => {
                let _ = world.insert(entity, geometry);
            }
        }
    }
}
