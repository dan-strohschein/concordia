//! In-game UI (since 1.2): widget boxes placed by anchors or by their parent's layout, what
//! they show, and themes (lengths in logical pixels, colours linear RGBA).

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::id::IxId;

/// One UI node: its box, how it lays out its children and what it shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxUiElement {
    /// Set on the top of a UI tree: its canvas.
    #[serde(default)]
    pub root: Option<IxUiRoot>,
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
}

fn yes() -> bool {
    true
}

/// The canvas of a UI tree's top.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxUiRoot {
    /// The base canvas size.
    pub canvas: [f64; 2],
    /// Whether the canvas scales to the viewport.
    #[serde(default)]
    pub stretch: bool,
    /// How a scaled canvas keeps its shape.
    #[serde(default)]
    pub aspect: IxUiAspect,
}

/// How a scaled canvas keeps its shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxUiAspect {
    /// Stretched to fill.
    Ignore,
    /// Uniform, with bars.
    #[default]
    Keep,
    /// Uniform; taller viewports show more height.
    KeepWidth,
    /// Uniform; wider viewports show more width.
    KeepHeight,
    /// Uniform; every viewport shows more.
    Expand,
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
    },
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
    },
    /// A bar between `min` and `max`.
    Progress {
        /// The value.
        value: f64,
        /// The empty end.
        min: f64,
        /// The full end.
        max: f64,
    },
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
    /// Text size.
    pub font_size: Option<f64>,
    /// Text colour.
    pub color: Option<[f64; 4]>,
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
