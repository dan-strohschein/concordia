//! Custom painting (M21 21.31): `UiCanvas`, a widget whose content is a retained list of draw
//! elements in its local space (Unreal's `NativePaint` / Slate's `OnPaint` with
//! `FSlateDrawElement` lines, boxes and custom vertices; Godot's `CanvasItem.draw_*`). Scripts
//! rebuild the list where Godot queues a redraw; the UI draws it every frame.

use crate::reference::AssetRef;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::ui::error::{UiError, finite, in_range};
use crate::ui::style::MAX_FONT_SIZE;
use crate::ui::widgets::{MAX_TEXT_BYTES, TextAlign, TextRun, UiText, Wrap, check_region};

mod geometry;

pub use geometry::{
    Affine, Tri, arc_points, band, circle_segments, fill_polygon, hairline_width, stroke,
};

/// The most elements one canvas holds.
pub const MAX_ELEMENTS: usize = 16 * 1024;
/// The most points one element holds.
pub const MAX_POINTS: usize = 64 * 1024;
/// The most points an arc is drawn with.
pub const MAX_ARC_POINTS: u32 = 4096;
/// Godot's default font size for `draw_string`.
pub const DEFAULT_TEXT_SIZE: f32 = 16.0;

/// A widget painted by a script: `elements` in paint order, in its local space (UI pixels,
/// origin at its top left, y down), drawn over its own widgets and under its children.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "UI", default)]
#[serde(default, deny_unknown_fields)]
pub struct UiCanvas {
    /// What to draw, in order.
    pub elements: Vec<DrawElement>,
    /// Cut drawing at the widget's rect.
    pub clip: bool,
}

impl Default for UiCanvas {
    fn default() -> Self {
        Self {
            elements: Vec::new(),
            clip: true,
        }
    }
}

/// One draw element. Widths of 0 or less draw a one-pixel hairline (Godot's `-1`); a polyline
/// whose last point equals its first is joined there as a closed outline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum DrawElement {
    /// A segment (`draw_line`).
    Line {
        /// The start.
        from: [f32; 2],
        /// The end.
        to: [f32; 2],
        /// Linear RGBA.
        #[reflect(widget = "color")]
        color: [f32; 4],
        /// The width in UI pixels.
        width: f32,
        /// Feathered edges.
        antialiased: bool,
    },
    /// Connected segments (`draw_polyline`, `draw_polyline_colors`), mitred at the joins.
    Polyline {
        /// Two or more points.
        points: Vec<[f32; 2]>,
        /// One color, or one per point (interpolated along the line).
        colors: Vec<[f32; 4]>,
        /// The width in UI pixels.
        width: f32,
        /// Feathered edges.
        antialiased: bool,
    },
    /// An arc (`draw_arc`): `points` points from `start` to `end` (radians, clockwise on screen
    /// from +x).
    Arc {
        /// The center.
        center: [f32; 2],
        /// The radius.
        radius: f32,
        /// The start angle.
        start: f32,
        /// The end angle.
        end: f32,
        /// How many points (2..=4096).
        points: u32,
        /// Linear RGBA.
        #[reflect(widget = "color")]
        color: [f32; 4],
        /// The width in UI pixels.
        width: f32,
        /// Feathered edges.
        antialiased: bool,
    },
    /// A circle, filled or outlined (`draw_circle`).
    Circle {
        /// The center.
        center: [f32; 2],
        /// The radius.
        radius: f32,
        /// Linear RGBA.
        #[reflect(widget = "color")]
        color: [f32; 4],
        /// Filled (else outlined at `width`).
        filled: bool,
        /// The outline's width in UI pixels.
        width: f32,
        /// Feathered edges.
        antialiased: bool,
    },
    /// A rectangle, filled or outlined on its edges (`draw_rect`).
    Rect {
        /// `[x, y, w, h]`.
        rect: [f32; 4],
        /// Linear RGBA.
        #[reflect(widget = "color")]
        color: [f32; 4],
        /// Filled (else outlined at `width`, centred on the edges).
        filled: bool,
        /// The outline's width in UI pixels.
        width: f32,
    },
    /// A filled simple polygon, convex or not, with per-vertex colors and an optional texture
    /// (`draw_polygon`, `draw_colored_polygon`; Slate's custom verts).
    Polygon {
        /// Three or more points.
        points: Vec<[f32; 2]>,
        /// One color, or one per point.
        colors: Vec<[f32; 4]>,
        /// None, or one normalized texture coordinate per point.
        uvs: Vec<[f32; 2]>,
        /// The image the uvs sample.
        texture: Option<AssetRef>,
    },
    /// An image (`draw_texture`, `draw_texture_rect`, `draw_texture_rect_region`).
    Texture {
        /// The image.
        texture: AssetRef,
        /// Its top left.
        position: [f32; 2],
        /// Its drawn size (none: the region's or image's pixel size).
        size: Option<[f32; 2]>,
        /// The pixels `[x, y, w, h]` to draw (none: all).
        region: Option<[u32; 4]>,
        /// Linear RGBA multiplier.
        #[reflect(widget = "color")]
        tint: [f32; 4],
    },
    /// A line of text from its baseline's left end (`draw_string`), through the UI's glyph atlas.
    Text {
        /// The first line's baseline, left end.
        position: [f32; 2],
        /// The text.
        text: String,
        /// The font family (none: the widget's).
        font: Option<AssetRef>,
        /// The size in UI pixels.
        size: f32,
        /// Linear RGBA.
        #[reflect(widget = "color")]
        color: [f32; 4],
        /// Alignment within `width`.
        align: TextAlign,
        /// The width to align within (none: the text's own).
        width: Option<f32>,
        /// Above zero, only the glyphs' outline reaching this far (UI pixels) is drawn, in
        /// `color` (M21 21.40: Godot's `draw_string_outline`; draw the string over it).
        #[serde(default)]
        outline: f32,
    },
    /// The transform for the elements after it (`draw_set_transform_matrix`): Godot's
    /// `Transform2D` columns `[x.x, x.y, y.x, y.y, origin.x, origin.y]`.
    Transform([f32; 6]),
}

/// The identity transform's columns.
pub const IDENTITY: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

impl UiCanvas {
    /// Checks limits, finite values and per-element counts; the field names the element.
    pub fn check(&self) -> Result<(), UiError> {
        if self.elements.len() > MAX_ELEMENTS {
            return Err(UiError::field(
                NAME,
                "elements",
                format!("{} elements; at most {MAX_ELEMENTS}", self.elements.len()),
            ));
        }
        for (i, e) in self.elements.iter().enumerate() {
            e.check(&format!("elements/{i}"))?;
        }
        Ok(())
    }

    /// Removes every element (the start of Godot's `_draw`).
    pub fn clear(&mut self) -> &mut Self {
        self.elements.clear();
        self
    }

    /// Adds a segment.
    pub fn line(&mut self, from: [f32; 2], to: [f32; 2], color: [f32; 4], width: f32) -> &mut Self {
        self.push(DrawElement::Line {
            from,
            to,
            color,
            width,
            antialiased: false,
        })
    }

    /// Adds a one-colored polyline.
    pub fn polyline(&mut self, points: Vec<[f32; 2]>, color: [f32; 4], width: f32) -> &mut Self {
        self.push(DrawElement::Polyline {
            points,
            colors: vec![color],
            width,
            antialiased: false,
        })
    }

    /// Adds an outlined arc.
    #[allow(clippy::too_many_arguments)]
    pub fn arc(
        &mut self,
        center: [f32; 2],
        radius: f32,
        start: f32,
        end: f32,
        points: u32,
        color: [f32; 4],
        width: f32,
    ) -> &mut Self {
        self.push(DrawElement::Arc {
            center,
            radius,
            start,
            end,
            points,
            color,
            width,
            antialiased: false,
        })
    }

    /// Adds a filled circle.
    pub fn circle(&mut self, center: [f32; 2], radius: f32, color: [f32; 4]) -> &mut Self {
        self.push(DrawElement::Circle {
            center,
            radius,
            color,
            filled: true,
            width: -1.0,
            antialiased: false,
        })
    }

    /// Adds a filled rectangle.
    pub fn rect(&mut self, rect: [f32; 4], color: [f32; 4]) -> &mut Self {
        self.push(DrawElement::Rect {
            rect,
            color,
            filled: true,
            width: -1.0,
        })
    }

    /// Adds a one-colored filled polygon.
    pub fn colored_polygon(&mut self, points: Vec<[f32; 2]>, color: [f32; 4]) -> &mut Self {
        self.push(DrawElement::Polygon {
            points,
            colors: vec![color],
            uvs: Vec::new(),
            texture: None,
        })
    }

    /// Adds a line of text at its baseline in the widget's font.
    pub fn string(
        &mut self,
        position: [f32; 2],
        text: impl Into<String>,
        size: f32,
        color: [f32; 4],
    ) -> &mut Self {
        self.push(DrawElement::Text {
            position,
            text: text.into(),
            font: None,
            size,
            color,
            align: TextAlign::Start,
            width: None,
            outline: 0.0,
        })
    }

    /// Adds a line of text's outline only, reaching `outline` pixels out (Godot's
    /// `draw_string_outline`; its `size` is the stroke's full width, so pass half of it).
    pub fn string_outline(
        &mut self,
        position: [f32; 2],
        text: impl Into<String>,
        size: f32,
        outline: f32,
        color: [f32; 4],
    ) -> &mut Self {
        self.push(DrawElement::Text {
            position,
            text: text.into(),
            font: None,
            size,
            color,
            align: TextAlign::Start,
            width: None,
            outline,
        })
    }

    /// Sets the transform for what follows from a position, a rotation (radians, clockwise on
    /// screen) and a scale (`draw_set_transform`).
    pub fn set_transform(
        &mut self,
        position: [f32; 2],
        rotation: f32,
        scale: [f32; 2],
    ) -> &mut Self {
        let (s, c) = rotation.sin_cos();
        self.push(DrawElement::Transform([
            c * scale[0],
            s * scale[0],
            -s * scale[1],
            c * scale[1],
            position[0],
            position[1],
        ]))
    }

    /// Appends any element.
    pub fn push(&mut self, element: DrawElement) -> &mut Self {
        self.elements.push(element);
        self
    }
}

const NAME: &str = "UiCanvas";

impl DrawElement {
    /// A text element as one unwrapped run and the width it aligns within (none for others).
    pub fn text_run(&self) -> Option<(UiText, Option<f32>)> {
        let Self::Text {
            text,
            font,
            size,
            color,
            align,
            width,
            ..
        } = self
        else {
            return None;
        };
        let run = TextRun {
            text: text.clone(),
            font: font.clone(),
            size: Some(*size),
            color: Some(*color),
            ..TextRun::default()
        };
        let ui = UiText {
            runs: vec![run],
            align: *align,
            wrap: Wrap::None,
            ..UiText::default()
        };
        Some((ui, *width))
    }

    fn check(&self, at: &str) -> Result<(), UiError> {
        let f = |field: &str| format!("{at}/{field}");
        match self {
            Self::Line {
                from,
                to,
                color,
                width,
                ..
            } => {
                finite(NAME, &f("from"), from)?;
                finite(NAME, &f("to"), to)?;
                finite(NAME, &f("color"), color)?;
                finite(NAME, &f("width"), &[*width])
            }
            Self::Polyline {
                points,
                colors,
                width,
                ..
            } => {
                check_points(&f("points"), points, 2)?;
                check_colors(&f("colors"), colors, points.len())?;
                finite(NAME, &f("width"), &[*width])
            }
            Self::Arc {
                center,
                radius,
                start,
                end,
                points,
                color,
                width,
                ..
            } => {
                finite(NAME, &f("center"), center)?;
                in_range(NAME, &f("radius"), *radius, 0.0, f32::MAX)?;
                finite(NAME, &f("start"), &[*start, *end])?;
                if !(2..=MAX_ARC_POINTS).contains(points) {
                    return Err(UiError::field(
                        NAME,
                        f("points"),
                        format!("{points} points; an arc has 2..={MAX_ARC_POINTS}"),
                    ));
                }
                finite(NAME, &f("color"), color)?;
                finite(NAME, &f("width"), &[*width])
            }
            Self::Circle {
                center,
                radius,
                color,
                width,
                ..
            } => {
                finite(NAME, &f("center"), center)?;
                in_range(NAME, &f("radius"), *radius, 0.0, f32::MAX)?;
                finite(NAME, &f("color"), color)?;
                finite(NAME, &f("width"), &[*width])
            }
            Self::Rect {
                rect, color, width, ..
            } => {
                finite(NAME, &f("rect"), rect)?;
                if rect[2] < 0.0 || rect[3] < 0.0 {
                    return Err(UiError::field(NAME, f("rect"), "size must not be negative"));
                }
                finite(NAME, &f("color"), color)?;
                finite(NAME, &f("width"), &[*width])
            }
            Self::Polygon {
                points,
                colors,
                uvs,
                ..
            } => {
                check_points(&f("points"), points, 3)?;
                check_colors(&f("colors"), colors, points.len())?;
                if !uvs.is_empty() && uvs.len() != points.len() {
                    return Err(UiError::field(
                        NAME,
                        f("uvs"),
                        format!(
                            "{} uvs for {} points; none or one each",
                            uvs.len(),
                            points.len()
                        ),
                    ));
                }
                uvs.iter().try_for_each(|uv| finite(NAME, &f("uvs"), uv))
            }
            Self::Texture {
                position,
                size,
                region,
                tint,
                ..
            } => {
                finite(NAME, &f("position"), position)?;
                if let Some(s) = size {
                    finite(NAME, &f("size"), s)?;
                }
                check_region(NAME, *region).map_err(|_| {
                    UiError::field(NAME, f("region"), "a region needs a width and a height")
                })?;
                finite(NAME, &f("tint"), tint)
            }
            Self::Text {
                position,
                text,
                size,
                color,
                width,
                outline,
                ..
            } => {
                finite(NAME, &f("position"), position)?;
                if text.len() > MAX_TEXT_BYTES {
                    return Err(UiError::field(
                        NAME,
                        f("text"),
                        format!("{} bytes; at most {MAX_TEXT_BYTES}", text.len()),
                    ));
                }
                in_range(NAME, &f("size"), *size, 1.0, MAX_FONT_SIZE)?;
                finite(NAME, &f("color"), color)?;
                in_range(
                    NAME,
                    &f("outline"),
                    *outline,
                    0.0,
                    crate::ui::style::MAX_TEXT_OUTLINE,
                )?;
                match width {
                    Some(w) => in_range(NAME, &f("width"), *w, 0.0, f32::MAX),
                    None => Ok(()),
                }
            }
            Self::Transform(m) => finite(NAME, &f("transform"), m),
        }
    }
}

fn check_points(at: &str, points: &[[f32; 2]], min: usize) -> Result<(), UiError> {
    if !(min..=MAX_POINTS).contains(&points.len()) {
        return Err(UiError::field(
            NAME,
            at,
            format!("{} points; needs {min}..={MAX_POINTS}", points.len()),
        ));
    }
    points.iter().try_for_each(|p| finite(NAME, at, p))
}

fn check_colors(at: &str, colors: &[[f32; 4]], points: usize) -> Result<(), UiError> {
    if colors.len() != 1 && colors.len() != points {
        return Err(UiError::field(
            NAME,
            at,
            format!(
                "{} colors for {points} points; one, or one each",
                colors.len()
            ),
        ));
    }
    colors.iter().try_for_each(|c| finite(NAME, at, c))
}
