//! Concordia in-game UI (M2 phase 2.7b, ADR-0060): retained widgets as ECS components, laid out
//! by taffy (flex, grid, stack) plus Godot-style anchors, text shaped by parley and rasterized by
//! swash into a glyph atlas, `.theme.ron` themes, and the draw list the renderer's UI pass draws.
//! Layout, text and atlases are derived presentation data; only the components are hashed.
#![forbid(unsafe_code)]

mod anchor {
    pub use concordia_script_protocol::ui::anchor::*;
}
mod assets;
mod atlas;
mod canvas {
    pub use concordia_script_protocol::ui::canvas::*;
}
mod components;
mod context;
mod controls {
    pub use concordia_script_protocol::ui::controls::*;
}
mod draw;
mod error {
    pub use concordia_script_protocol::ui::error::*;
}
mod focus;
mod fonts;
mod geom {
    pub use concordia_script_protocol::ui::geom::*;
}
mod geometry;
mod hit;
mod interact;
mod layout;
mod material;
mod methods;
mod module;
mod outline;
mod node {
    pub use concordia_script_protocol::ui::node::*;
}
mod paint;
mod parts;
mod play;
mod sim_assets;
mod root {
    pub use concordia_script_protocol::ui::root::*;
}
mod scene;
mod style {
    pub use concordia_script_protocol::ui::style::*;
}
mod text;
mod text_effect {
    pub use concordia_script_protocol::ui::text_effect::*;
}
mod text_fx;
mod textbox {
    pub use concordia_script_protocol::ui::textbox::*;
}
mod theme;
mod widgets {
    pub use concordia_script_protocol::ui::widgets::*;
}
mod world_text;

pub use anchor::{PRESETS, Preset, anchored_rect};
pub use assets::{AssetCache, DbAssets, ImageData, MemoryAssets, UiAssets};
pub use atlas::{AtlasPage, GlyphAtlas, GlyphSlot, PAGE_SIZE};
pub use canvas::{
    Affine, DEFAULT_TEXT_SIZE, DrawElement, IDENTITY, MAX_ARC_POINTS, MAX_ELEMENTS, MAX_POINTS,
    Tri, UiCanvas, arc_points, band, circle_segments, fill_polygon, hairline_width, stroke,
};
pub use components::register_types;
pub use concordia_script_protocol::ui::UiGeometry;
pub use concordia_script_protocol::ui::{
    MAX_MODULATE, MAX_RENDER_SCALE, Modulate, NavDir, RenderTransform, UiBlend, UiFocusRequest,
    UiNavigation, WHITE, check_modulate,
};
pub use context::UiContext;
pub use controls::{
    ActionOn, FocusMode, Grab, MAX_LABEL_BYTES, MAX_OPTIONS, MAX_TITLES, MAX_TOOLTIP_BYTES,
    ScrollBar, TabLook, TabStyles, ToggleLook, UiButton, UiDropdown, UiFocus, UiFocusChanged,
    UiHoverChanged, UiKeyAccept, UiKeyInput, UiModal, UiPointerInput, UiPointerKind, UiPressed,
    UiScroll, UiSelected, UiSlider, UiSounds, UiState, UiTabs, UiToggle, UiToggled, UiTooltip,
    UiValueChanged, UiVisibilityChanged,
};
pub use draw::{
    BOUNDS_COLOR, FOCUS_COLOR, KNOB_DARK, LIST_BG, TIP_BG, draw_list, half_texel_inset,
};
pub use error::UiError;
pub use focus::{
    Dir, arrow, focusable, navigable, navigations, opts_in, publish_navigation, step, tab_order,
};
pub use fonts::{Font, FontImporter, FontSource, NoFonts, UiFonts, font_families, read_font};
pub use geom::{Edges, Rect};
pub use geometry::{geometries, publish_geometry};
pub use hit::{Hit, HitPart, Index, hit_test, hit_with, stops};
pub use interact::{
    CLICK, CTRL, Consumed, KEYS, Keys, POINTER, Press, SCROLL, SHIFT, UiInput, VIEWPORT, interact,
    sim_viewport,
};
pub use layout::{
    NodeLayout, RootLayout, UiLayout, compute_layout, compute_layout_seen, widget_state,
};
pub use material::{BakeIn, MAX_BAKE, UI_TEXTURE, UiPainter, bake, bake_key};
pub use methods::{
    LineReport, NodeReport, ProblemReport, RootReport, UiClipboardGet, UiClipboardParams,
    UiClipboardResult, UiHitTest, UiHitTestParams, UiHitTestResult, UiInspect, UiInspectParams,
    UiInspectResult,
};
pub use module::{UI_BOUNDS_LAYER, UiCore, UiLens, UiModule, UiShared};
pub use node::{
    Align, Anchored, Direction, Flex, Grid, Grow, Justify, Layout, Length, MAX_TRACKS,
    PointerFilter, Position, Track, UiNode,
};
pub use outline::{Dilated, MAX_OUTLINE, dilate};
pub use paint::{
    Piece, background_paint, image_quads, nine_patch_quads, progress_fill, separator_rect,
};
pub use parts::{
    Bar, CARET_MARGIN, CARET_W, GRABBER, ICON_GAP, Label, List, MIN_THUMB, Parts, ROW_PAD,
    ROW_TEXT_X, Row, SLIDER_SIZE, SPIN_W, TAB_PAD_X, TAB_PAD_Y, TEXT_BOX_SIZE, TIP_OFFSET, TIP_PAD,
    TRACK, TextBoxParts, Tip, clamp_offset, dropdown_arrow, first_row, list_rect, offset_for_thumb,
    scroll_bars, slider_parts, slider_value_at, tab_padding, tab_row_height, tip_rect, toggle_knob,
};
pub use play::{INTERACT, VISIBILITY, add_interact, add_visibility, preload, preload_templates};
pub use root::{
    Aspect, CanvasMap, MAX_CANVAS, RootSpace, Stretch, UiBlendSpace, UiRoot, canvas_map,
};
pub use scene::{UiElement, UiScene, UiTree};
pub use style::{
    Background, Border, Cursor, GradientStop, MAX_FONT_SIZE, MAX_STOPS, MAX_TEXT_OUTLINE,
    MIN_STOPS, MONO, ResolvedStyle, SANS, TextOutline, TextShadow, UiStyle, UiThemed, WidgetState,
};
pub use text::{ELLIPSIS, PlacedGlyph, TextBlock, TextLine, byte_at, caret_x, shape};
pub use text_effect::{MAX_EFFECT_OFFSET, MAX_EFFECT_RATE, MAX_TEXT_EFFECTS, TextEffect};
pub use text_fx::{GlyphAt, GlyphFx, glyph_fx};
pub use textbox::{
    EditResult, MASK, MAX_AFFIX, MAX_BOX_BYTES, MAX_LEN, MAX_SELECTED, UiClipboard, UiList,
    UiSpinBox, UiTextBox, UiTextChanged, UiTextSubmitted, edit,
};
pub use theme::{Theme, ThemeClass, ThemeImporter, read_theme, resolve, write_theme};
pub use widgets::{
    AxisStretch, FillMode, ImageExpand, ImageMode, ImageStates, MAX_TEXT_BYTES, MAX_TILES,
    Orientation, Overflow, RadialFill, TextAlign, TextRun, UiImage, UiNinePatch, UiProgress,
    UiSeparator, UiText, VAlign, Wrap,
};
pub use world_text::WorldText;

/// The importers every project registers for UI (`font`: ttf, otf; `theme`: .theme.ron).
pub fn importers() -> Vec<std::sync::Arc<dyn concordia_assets::Importer>> {
    vec![
        std::sync::Arc::new(FontImporter),
        std::sync::Arc::new(ThemeImporter),
    ]
}
