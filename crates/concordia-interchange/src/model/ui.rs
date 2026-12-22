//! In-game UI (since 1.3): widget boxes placed by anchors or by their parent's layout, what
//! they show, and themes (lengths in logical pixels, colours linear RGBA).

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::id::IxId;

/// One UI node: its box, how it lays out its children and what it shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxUiElement {
    /// The top of a UI tree: it gets a root with the document's `ui` scaling.
    #[serde(default)]
    pub root: bool,
    /// Where the box goes.
    pub placement: IxUiPlacement,
    /// How the children lay out.
    #[serde(default)]
    pub layout: IxUiLayout,
    /// Space inside the box around the children `[left, top, right, bottom]`.
    #[serde(default)]
    pub padding: [f64; 4],
    /// Drawn and laid out.
    #[serde(default = "yes")]
    pub visible: bool,
    /// Clips the children to the box.
    #[serde(default)]
    pub clip: bool,
    /// Whether the pointer stops here.
    #[serde(default)]
    pub pointer: IxUiPointer,
    /// Draw order among siblings (higher on top).
    #[serde(default)]
    pub z: i32,
    /// What it shows.
    #[serde(default)]
    pub widget: IxUiWidget,
    /// Its own look, over the theme's.
    #[serde(default)]
    pub style: Option<IxUiStyle>,
    /// The theme this node sets for itself and its descendants.
    #[serde(default)]
    pub theme: Option<IxId>,
    /// The class its theme look comes from (e.g. "Button").
    #[serde(default)]
    pub class: String,
    /// How the laid-out box and its subtree are drawn (since 1.38; layout ignores it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render: Option<IxUiRender>,
    /// Multiplies the colour of the box and its subtree, linear RGBA (since 1.38).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modulate: Option<[f64; 4]>,
    /// Multiplies the box's own colour only, linear RGBA (since 1.38).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_modulate: Option<[f64; 4]>,
    /// How an interactive widget takes keyboard focus (none: the engine's default, every way;
    /// since 1.40).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<IxUiFocusMode>,
    /// A `Ui`-domain material filling the box (Godot's `CanvasItem.material` with a
    /// `canvas_item` shader; Unreal's widget material brush; since 1.46).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<IxId>,
    /// How the box's own drawing combines with what is under it (Godot's
    /// `CanvasItemMaterial.blend_mode`; since 1.64).
    #[serde(default, skip_serializing_if = "IxUiBlend::is_mix")]
    pub blend: IxUiBlend,
}

/// How a box's own drawing combines with what is under it (since 1.64).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxUiBlend {
    /// Over it by its alpha.
    #[default]
    Mix,
    /// Adds its colour times its alpha.
    Add,
    /// Subtracts its colour times its alpha.
    Subtract,
}

impl IxUiBlend {
    /// Whether this is the default, [`Mix`](Self::Mix).
    pub fn is_mix(&self) -> bool {
        *self == Self::Mix
    }
}

/// How a widget takes keyboard focus (since 1.40): Godot's `focus_mode`, Unreal's
/// `IsFocusable`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxUiFocusMode {
    /// By click, Tab, arrows and scripts.
    All,
    /// By click and scripts only.
    Click,
    /// Never.
    None,
}

/// A box's render transform (since 1.38): scaled and turned about a pivot given in pixels from
/// its top left.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxUiRender {
    /// Scale per axis (negative mirrors).
    pub scale: [f64; 2],
    /// Clockwise turn on screen, in degrees.
    pub angle: f64,
    /// The pivot, in pixels from the box's top left.
    pub pivot_offset: [f64; 2],
}

fn yes() -> bool {
    true
}

/// Where a box goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxUiPlacement {
    /// Pinned in the parent: each edge at `anchor × parent size + offset`.
    Anchored {
        /// Anchor fractions `[left, top, right, bottom]`.
        anchors: [f64; 4],
        /// Pixel offsets `[left, top, right, bottom]`.
        offsets: [f64; 4],
        /// Which side moves when too narrow.
        grow_h: IxUiGrow,
        /// Which side moves when too short.
        grow_v: IxUiGrow,
        /// The least `[width, height]` the box keeps whatever its anchors and offsets give
        /// (Godot's `custom_minimum_size`; since 1.64).
        #[serde(default, skip_serializing_if = "is_zero2")]
        min_size: [f64; 2],
    },
    /// Laid out by the parent's layout.
    InFlow {
        /// Minimum `[width, height]`.
        #[serde(default)]
        min_size: [f64; 2],
        /// Takes spare width.
        #[serde(default)]
        expand_h: bool,
        /// Takes spare height.
        #[serde(default)]
        expand_v: bool,
        /// Where the box sits across its slot's width when it doesn't fill it (since 1.53).
        #[serde(default, skip_serializing_if = "IxUiAlign::is_fill")]
        align_h: IxUiAlign,
        /// Where the box sits across its slot's height (since 1.53).
        #[serde(default, skip_serializing_if = "IxUiAlign::is_fill")]
        align_v: IxUiAlign,
    },
}

/// A box's place in its slot along one axis (since 1.53; Unreal's slot alignment, Godot's
/// shrink size flags).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxUiAlign {
    /// Fills the slot.
    #[default]
    Fill,
    /// At its least size at the start.
    Start,
    /// At its least size, centred.
    Center,
    /// At its least size at the end.
    End,
}

impl IxUiAlign {
    /// Whether the box fills its slot (the default).
    pub fn is_fill(&self) -> bool {
        *self == Self::Fill
    }
}

/// Which way a too-small anchored box grows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxUiGrow {
    /// Toward the left or top.
    Begin,
    /// Toward the right or bottom.
    #[default]
    End,
    /// Both ways.
    Both,
}

/// How a node lays out its in-flow children.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub enum IxUiLayout {
    /// Children place themselves (anchored).
    #[default]
    Free,
    /// Left to right.
    Row {
        /// Gap between children.
        gap: f64,
    },
    /// Top to bottom.
    Column {
        /// Gap between children.
        gap: f64,
    },
    /// Rows of `columns` cells sized to their content.
    Grid {
        /// Columns (≥ 1).
        columns: u32,
        /// Gaps `[between columns, between rows]`.
        gap: [f64; 2],
    },
    /// Children overlap, each filling the box.
    Stack,
    /// Children centred at their own size.
    Center,
}

/// Whether the pointer stops at a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxUiPointer {
    /// Stops it.
    #[default]
    Stop,
    /// Takes it, and lets what is below take it too.
    Pass,
    /// Never takes it.
    Ignore,
}

/// What a node shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
// A document model read once per import; tab looks make `Tabs` the largest variant.
#[allow(clippy::large_enum_variant)]
pub enum IxUiWidget {
    /// Nothing (a box or container).
    #[default]
    None,
    /// A label.
    Text(IxUiText),
    /// A clickable button with a label.
    Button(IxUiText),
    /// A picture.
    Image {
        /// The image asset (none: nothing drawn).
        #[serde(default)]
        image: Option<IxId>,
        /// How it fills the box.
        #[serde(default)]
        mode: IxUiImageMode,
        /// What its texture adds to the box's minimum size (since 1.64).
        #[serde(default, skip_serializing_if = "IxUiImageExpand::is_keep")]
        expand: IxUiImageExpand,
    },
    /// A picture cut into nine parts whose corners keep their size (since 1.21).
    NinePatch(IxUiNinePatch),
    /// A bar between `min` and `max`.
    Progress {
        /// The value.
        value: f64,
        /// The empty end.
        min: f64,
        /// The full end.
        max: f64,
    },
    /// A bar drawn from pictures (since 1.29).
    TextureProgress(IxUiTextureProgress),
    /// A clickable picture (since 1.29).
    ImageButton {
        /// The resting picture (none: an invisible button).
        #[serde(default)]
        image: Option<IxId>,
        /// How it fills the box.
        #[serde(default)]
        mode: IxUiImageMode,
        /// The pictures of its other states (since 1.53).
        #[serde(default, skip_serializing_if = "IxUiImageStates::is_empty")]
        states: IxUiImageStates,
    },
    /// Clips its children and scrolls them (since 1.29).
    Scroll {
        /// The horizontal bar.
        #[serde(default)]
        horizontal: IxUiScrollBar,
        /// The vertical bar.
        #[serde(default)]
        vertical: IxUiScrollBar,
        /// How far the content starts scrolled, in pixels.
        #[serde(default)]
        offset: [f64; 2],
    },
    /// Pages under a row of titles; only the selected child shows (since 1.29).
    Tabs {
        /// The shown page.
        #[serde(default)]
        selected: u32,
        /// One title per page.
        #[serde(default)]
        titles: Vec<String>,
        /// The tab titles' looks by state (since 1.53).
        #[serde(default, skip_serializing_if = "IxUiTabStyles::is_default")]
        styles: IxUiTabStyles,
    },
    /// A button showing the chosen option; opens a list (since 1.45; Godot's `OptionButton`,
    /// Unreal's `UComboBoxString`).
    Dropdown {
        /// The choices.
        #[serde(default)]
        options: Vec<String>,
        /// The chosen one.
        #[serde(default)]
        selected: Option<u32>,
        /// Each option's icon (none: no icon).
        #[serde(default)]
        icons: Vec<Option<IxId>>,
    },
    /// A number typed or stepped (since 1.45; Godot's `SpinBox`, Unreal's `SSpinBox`).
    SpinBox {
        /// The value.
        value: f64,
        /// The low end.
        min: f64,
        /// The high end.
        max: f64,
        /// What the arrows add.
        step: f64,
        /// Shown before the value.
        #[serde(default)]
        prefix: String,
        /// Shown after the value (e.g. `%`).
        #[serde(default)]
        suffix: String,
    },
}

/// When a scroll bar shows (since 1.29).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxUiScrollBar {
    /// When the content overflows that axis.
    #[default]
    Auto,
    /// Always.
    Always,
    /// Never; the axis doesn't scroll.
    Never,
}

/// How a picture bar fills (since 1.29), in Godot's and the engine's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxUiFill {
    /// From the left.
    #[default]
    LeftToRight,
    /// From the right.
    RightToLeft,
    /// From the top.
    TopToBottom,
    /// From the bottom.
    BottomToTop,
    /// Clockwise around the centre.
    Clockwise,
    /// Counter-clockwise around the centre.
    CounterClockwise,
    /// Outward from the vertical centre line.
    BilinearH,
    /// Outward from the horizontal centre line.
    BilinearV,
    /// Both ways around the centre.
    ClockwiseAndCounter,
}

/// A bar drawn from pictures: `progress` revealed by the value over `under`, `over` on top
/// (since 1.29).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxUiTextureProgress {
    /// The value.
    pub value: f64,
    /// The empty end.
    pub min: f64,
    /// The full end.
    pub max: f64,
    /// How it fills.
    #[serde(default)]
    pub fill: IxUiFill,
    /// Drawn under the fill.
    #[serde(default)]
    pub under: Option<IxId>,
    /// Revealed by the fill.
    #[serde(default)]
    pub progress: Option<IxId>,
    /// Drawn over the fill.
    #[serde(default)]
    pub over: Option<IxId>,
    /// Multiplies the progress picture.
    #[serde(default = "white")]
    pub tint: [f64; 4],
    /// Radial fills start here, degrees clockwise from up.
    #[serde(default)]
    pub radial_start_deg: f64,
    /// Radial fills sweep this far, in degrees (0..=360).
    #[serde(default = "full_turn")]
    pub radial_sweep_deg: f64,
}

fn full_turn() -> f64 {
    360.0
}

/// A nine-part picture (since 1.21).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxUiNinePatch {
    /// The image asset.
    pub image: IxId,
    /// A sub-rect `[x, y, w, h]` in image pixels (none: all of it).
    #[serde(default)]
    pub region: Option<[f64; 4]>,
    /// The fixed borders in image pixels: left, top, right, bottom.
    pub margins: [f64; 4],
    /// Horizontal edges and centre repeat rather than stretch.
    #[serde(default)]
    pub tile_h: bool,
    /// Vertical edges and centre repeat rather than stretch.
    #[serde(default)]
    pub tile_v: bool,
    /// Draws the centre part.
    #[serde(default = "yes")]
    pub draw_center: bool,
    /// Colour multiplier.
    #[serde(default = "white")]
    pub tint: [f64; 4],
}

fn white() -> [f64; 4] {
    [1.0; 4]
}

/// Text in a box.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxUiText {
    /// The text.
    pub text: String,
    /// Horizontal alignment.
    #[serde(default)]
    pub align: IxUiTextAlign,
    /// Vertical alignment.
    #[serde(default)]
    pub valign: IxUiTextVAlign,
    /// Breaks lines at words.
    #[serde(default)]
    pub wrap: bool,
    /// Styled runs that replace `text` when there are any (since 1.21).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<IxUiTextRun>,
}

/// A run of text with its own look (since 1.21); unset fields come from the element's style.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct IxUiTextRun {
    /// The text.
    pub text: String,
    /// Bold.
    pub bold: bool,
    /// Italic.
    pub italic: bool,
    /// Underlined.
    pub underline: bool,
    /// Struck through.
    pub strikethrough: bool,
    /// Colour.
    pub color: Option<[f64; 4]>,
    /// Text size.
    pub size: Option<f64>,
    /// A link target the run stands for.
    pub link: Option<String>,
    /// Animated glyph effects, in order (since 1.34).
    pub effects: Vec<IxUiTextEffect>,
}

/// An animated per-glyph text effect (since 1.34; Unreal's rich-text decorators, Godot's
/// `RichTextLabel` effect tags). Rates in hertz, lengths in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxUiTextEffect {
    /// Up and down along a sine wave.
    Wave {
        /// Peak offset.
        amplitude: f64,
        /// Cycles per second.
        frequency: f64,
        /// Distance along the line for one cycle.
        wavelength: f64,
    },
    /// Round a circle.
    Tornado {
        /// Radius.
        radius: f64,
        /// Turns per second.
        frequency: f64,
        /// Distance along the line for one turn.
        wavelength: f64,
    },
    /// Jitter.
    Shake {
        /// Largest offset per axis.
        level: f64,
        /// New offsets per second.
        rate: f64,
    },
    /// Hue cycling.
    Rainbow {
        /// Hue cycles per second.
        frequency: f64,
        /// Distance along the line for one hue cycle.
        wavelength: f64,
        /// Saturation, 0..=1.
        saturation: f64,
        /// Value, 0..=1.
        value: f64,
    },
    /// A colour multiplier eased in and out.
    Pulse {
        /// Pulses per second.
        frequency: f64,
        /// The multiplier at the peak (linear RGBA).
        color: [f64; 4],
    },
    /// Alpha falling to zero along the run.
    Fade {
        /// The first fading glyph in the run.
        start: u32,
        /// Glyphs over which it fades.
        length: u32,
    },
}

/// Horizontal text alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxUiTextAlign {
    /// Left.
    #[default]
    Start,
    /// Centred.
    Center,
    /// Right.
    End,
    /// Both edges.
    Justify,
}

/// Vertical text alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxUiTextVAlign {
    /// Top.
    #[default]
    Top,
    /// Centred.
    Center,
    /// Bottom.
    Bottom,
}

/// What a picture's texture adds to its box's minimum size (since 1.64; Godot's `expand_mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxUiImageExpand {
    /// The texture's size.
    #[default]
    Keep,
    /// Nothing.
    Ignore,
    /// Width at least the box's height.
    FitWidth,
    /// Width at least the box's height times the texture's aspect.
    FitWidthProportional,
    /// Height at least the box's width.
    FitHeight,
    /// Height at least the box's width over the texture's aspect.
    FitHeightProportional,
}

impl IxUiImageExpand {
    /// Whether this is the default, [`Keep`](Self::Keep).
    pub fn is_keep(&self) -> bool {
        *self == Self::Keep
    }
}

fn is_zero2(v: &[f64; 2]) -> bool {
    *v == [0.0; 2]
}

/// How a picture fills its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxUiImageMode {
    /// Stretched.
    #[default]
    Scale,
    /// Repeated at its own size.
    Tile,
    /// Its own size at the top left.
    Keep,
    /// Its own size, centred.
    KeepCentered,
    /// Fit inside, top left.
    KeepAspect,
    /// Fit inside, centred.
    KeepAspectCentered,
    /// Cover the box, centred.
    KeepAspectCovered,
}

/// A picture per widget state (since 1.53; none: the resting picture).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct IxUiImageStates {
    /// Under the pointer.
    pub hovered: Option<IxId>,
    /// Held down.
    pub pressed: Option<IxId>,
    /// Disabled.
    pub disabled: Option<IxId>,
    /// Focused.
    pub focused: Option<IxId>,
}

impl IxUiImageStates {
    /// Whether no state has its own picture.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A tab title's look in each state (since 1.53).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct IxUiTabStyles {
    /// The shown page's tab.
    pub selected: IxUiTabLook,
    /// The other tabs.
    pub unselected: IxUiTabLook,
    /// A tab under the pointer that isn't selected.
    pub hovered: IxUiTabLook,
}

/// One tab state's look (since 1.53): fill, border, corners and text colour, and a nine-part
/// picture over them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct IxUiTabLook {
    /// Fill, border, corners and text colour.
    pub style: IxUiStyle,
    /// A picture behind the title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<IxUiNinePatch>,
    /// Space between the tab's edges and its title, `[left, top, right, bottom]` (since 1.55).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub padding: Option<[f64; 4]>,
}

impl IxUiTabStyles {
    /// Whether every state takes the default look.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A look; unset fields come from the theme.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct IxUiStyle {
    /// The box's fill.
    pub background: Option<[f64; 4]>,
    /// Border width.
    pub border_width: Option<f64>,
    /// Border colour.
    pub border_color: Option<[f64; 4]>,
    /// Corner radii `[top left, top right, bottom right, bottom left]`.
    pub radius: Option<[f64; 4]>,
    /// The border fades into the fill (since 1.21).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_blend: Option<bool>,
    /// Text size.
    pub font_size: Option<f64>,
    /// Text colour.
    pub color: Option<[f64; 4]>,
    /// An outline around the text (since 1.33).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_outline: Option<IxTextOutline>,
    /// A shadow behind the text (since 1.33).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_shadow: Option<IxTextShadow>,
    /// The text's font, a font asset (since 1.53).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<IxId>,
    /// Extra space between text lines in pixels, negative to tighten (since 1.55).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_spacing: Option<f64>,
}

/// A text outline: its reach from each glyph's edge in pixels and its colour (since 1.33).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxTextOutline {
    /// Reach in pixels.
    pub width: f64,
    /// Linear RGBA.
    pub color: [f64; 4],
}

/// A text shadow: its offset in pixels, colour and own outline (since 1.33).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxTextShadow {
    /// Offset in pixels (+x right, +y down).
    pub offset: [f64; 2],
    /// Linear RGBA.
    pub color: [f64; 4],
    /// The shadow's outline reach in pixels.
    #[serde(default)]
    pub outline: f64,
}

/// A theme: looks by class name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxUiTheme {
    /// Source-stable id.
    pub id: IxId,
    /// Display name (also the file name).
    pub name: String,
    /// Class name → looks.
    #[serde(default)]
    pub classes: BTreeMap<String, IxUiThemeClass>,
}

/// One class's look and what each state changes.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct IxUiThemeClass {
    /// Always applies.
    pub base: IxUiStyle,
    /// Under the pointer.
    pub hover: IxUiStyle,
    /// Held down.
    pub pressed: IxUiStyle,
    /// Disabled.
    pub disabled: IxUiStyle,
    /// Focused.
    pub focused: IxUiStyle,
}
