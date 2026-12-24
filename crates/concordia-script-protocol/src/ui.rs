//! The in-game UI's components and signals (ADR-0060), moved from `concordia-ui` (M21 21.37) so
//! gameplay scripts build, edit and remove widget trees with the engine's own types (Unreal's
//! UMG widget classes; Godot's `Control` nodes). `concordia-ui` re-exports every item where it
//! was and keeps layout, text, drawing and interaction.

pub mod anchor;
pub mod canvas;
pub mod controls;
pub mod error;
pub mod geom;
pub mod geometry;
pub mod navigation;
pub mod node;
pub mod root;
pub mod style;
pub mod text_effect;
pub mod textbox;
pub mod transform;
pub mod widgets;

pub use anchor::{PRESETS, Preset, anchored_rect};
pub use canvas::{
    Affine, DEFAULT_TEXT_SIZE, DrawElement, IDENTITY, MAX_ARC_POINTS, MAX_ELEMENTS, MAX_POINTS,
    Tri, UiCanvas, arc_points, band, circle_segments, fill_polygon, hairline_width, stroke,
};
pub use controls::{
    ActionOn, FocusMode, Grab, MAX_ACCEPTED_KEYS, MAX_LABEL_BYTES, MAX_OPTIONS, MAX_TITLES,
    MAX_TOOLTIP_BYTES, ScrollBar, ToggleLook, UiButton, UiDropdown, UiFocus, UiFocusChanged,
    UiHoverChanged, UiKeyAccept, UiKeyInput, UiModal, UiPointerInput, UiPointerKind, UiPressed,
    UiScroll, UiSelected, UiSlider, UiSounds, UiState, UiTabs, UiToggle, UiToggled, UiTooltip,
    UiValueChanged, UiVisibilityChanged,
};
pub use error::UiError;
pub use geom::{Edges, Rect};
pub use geometry::UiGeometry;
pub use navigation::{NavDir, UiFocusRequest, UiNavigation};
pub use node::{
    Align, Anchored, Direction, Flex, Grid, Grow, Justify, Layout, Length, MAX_TRACKS,
    PointerFilter, Position, Track, UiNode,
};
pub use root::{
    Aspect, CanvasMap, MAX_CANVAS, RootSpace, Stretch, UiBlendSpace, UiRoot, canvas_map,
};
pub use style::{
    Background, Border, Cursor, GradientStop, MAX_FONT_SIZE, MAX_STOPS, MAX_TEXT_OUTLINE,
    MIN_STOPS, MONO, ResolvedStyle, SANS, TextOutline, TextShadow, UiStyle, UiThemed, WidgetState,
};
pub use text_effect::{
    MAX_EFFECT_OFFSET, MAX_EFFECT_RATE, MAX_TEXT_EFFECTS, TextEffect, check_effects,
};
pub use textbox::{
    EditResult, MASK, MAX_BOX_BYTES, MAX_LEN, MAX_SELECTED, UiClipboard, UiList, UiSpinBox,
    UiTextBox, UiTextChanged, UiTextSubmitted, edit,
};
pub use transform::{
    MAX_MODULATE, MAX_RENDER_SCALE, Modulate, RenderTransform, UiBlend, WHITE, check_modulate,
};
pub use widgets::{
    AxisStretch, FillMode, ImageExpand, ImageMode, MAX_TEXT_BYTES, MAX_TILES, Orientation,
    Overflow, RadialFill, TextAlign, TextRun, UiImage, UiNinePatch, UiProgress, UiSeparator,
    UiText, VAlign, Wrap,
};

/// A UI component a widget is built from, checked before it is sent (M21 21.37).
pub trait UiComponent: concordia_reflect::Reflect + serde::Serialize {
    /// Checks the value, naming the field at fault.
    fn check_component(&self) -> Result<(), UiError>;
}

macro_rules! ui_components {
    ($($t:ty),* $(,)?) => {
        $(impl UiComponent for $t {
            fn check_component(&self) -> Result<(), UiError> {
                self.check()
            }
        })*
    };
}

ui_components!(
    UiRoot,
    UiNode,
    UiStyle,
    UiThemed,
    UiText,
    UiImage,
    UiNinePatch,
    UiProgress,
    UiSeparator,
    UiCanvas,
    UiState,
    UiButton,
    UiToggle,
    UiSlider,
    UiDropdown,
    UiTabs,
    UiTooltip,
    UiScroll,
    UiFocus,
    UiSounds,
    UiTextBox,
    UiSpinBox,
    UiList,
    UiKeyAccept,
    UiModal,
);
