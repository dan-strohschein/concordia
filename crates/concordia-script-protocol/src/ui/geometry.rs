//! A widget's laid-out geometry for gameplay (M21 21.43): Unreal's `GetCachedGeometry` /
//! `GetTickSpaceGeometry` (`FGeometry`'s local size and absolute position), Godot's `Control`
//! `size`, `position`, `global_position`, `get_rect` and `get_global_rect`.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::ui::geom::Rect;

/// Where layout last placed a widget, written by the UI's simulation (`ui.interact`, at the start
/// of each tick, `PrePhysics`) for every laid-out node, and only when it changed. Like Unreal's
/// cached geometry it is the last layout's: edits made later in a tick show the next tick. Engine
/// written; a script's write is replaced at the next layout.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "UI", default)]
#[serde(default, deny_unknown_fields)]
pub struct UiGeometry {
    /// Its box relative to its parent widget's box (a root's is its canvas), in UI pixels
    /// (Godot's `position` and `size`, `get_rect`).
    pub local: Rect,
    /// Its box in its root's canvas space, in UI pixels (Godot's `global_position`,
    /// `get_global_rect`).
    pub canvas: Rect,
    /// Its box less padding, in canvas space.
    pub content: Rect,
    /// Its box on the viewport, in logical pixels, after the root's stretch (Unreal's absolute
    /// position and size).
    pub viewport: Rect,
}

impl UiGeometry {
    /// Its size in UI pixels (Godot's `size`, Unreal's `GetLocalSize`).
    pub fn size(&self) -> [f32; 2] {
        [self.local.w, self.local.h]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_is_the_local_box() {
        let g = UiGeometry {
            local: Rect::new(5.0, 6.0, 30.0, 40.0),
            ..UiGeometry::default()
        };
        assert_eq!(g.size(), [30.0, 40.0]);
    }
}
