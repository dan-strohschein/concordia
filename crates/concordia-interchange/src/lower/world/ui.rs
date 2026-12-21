//! UI → `concordia-ui`: each element's box (`UiNode`, and `UiRoot` at the top), what it shows,
//! its own look and the theme it inherits; themes → `.theme.ron`.

use std::collections::{BTreeMap, BTreeSet};

use concordia_assets::AssetRef;
use concordia_core::id::AssetId;
use concordia_ui::{
    Align, Anchored, AxisStretch, Background, Border, Direction, Edges, FillMode, Flex, Grid, Grow,
    ImageExpand, ImageMode, Justify, Layout, Length, PointerFilter, Position, RadialFill,
    ScrollBar, TextAlign, TextRun, Theme, ThemeClass, Track, UiButton, UiImage, UiNinePatch,
    UiNode, UiProgress, UiScroll, UiStyle, UiTabs, UiText, UiThemed, VAlign, Wrap, write_theme,
};
use concordia_ui::{
    FocusMode, ImageStates, MAX_AFFIX, MAX_MODULATE, MAX_TEXT_OUTLINE, RenderTransform, TabLook,
    TabStyles, TextEffect, TextOutline, TextShadow, UiBlend, UiDropdown, UiFocus, UiSpinBox,
    UiTextBox, WHITE,
};

use super::super::assets::Assets;
use super::super::ctx::{Ctx, entry, source};
use super::super::entity::{Lowered, Named, Refs, named};
use super::super::names::unique_slugs;
use super::super::{PlannedAsset, PlannedContent, PlannedFile};
use crate::IxId;
use crate::model::{
    IxDocument, IxUiAlign, IxUiBlend, IxUiElement, IxUiFill, IxUiFocusMode, IxUiGrow,
    IxUiImageExpand, IxUiImageMode, IxUiImageStates, IxUiLayout, IxUiNinePatch, IxUiPlacement,
    IxUiPointer, IxUiRender, IxUiScrollBar, IxUiStyle, IxUiTabLook, IxUiText, IxUiTextAlign,
    IxUiTextEffect, IxUiTextRun, IxUiTextVAlign, IxUiTextureProgress, IxUiTheme, IxUiThemeClass,
    IxUiWidget,
};
use crate::report::{ReportCategory, Severity, SourceRef};

const C: ReportCategory = ReportCategory::Ui;

/// A lowered theme: its asset and the classes it styles.
pub(crate) struct ThemeRef {
    pub id: AssetId,
    pub classes: BTreeSet<String>,
}

/// What an element inherits from its ancestors.
#[derive(Clone, Copy, Default)]
pub(crate) struct UiScope<'d> {
    /// The nearest theme set on the element or an ancestor.
    pub theme: Option<&'d IxId>,
    /// The parent element's layout, if the parent is an element.
    pub parent_layout: Option<&'d IxUiLayout>,
}

/// Every theme as `<dest>/ui/<name>.theme.ron`.
pub(crate) fn themes(
    doc: &IxDocument,
    assets: &Assets<'_>,
    ctx: &mut Ctx<'_>,
) -> (Vec<PlannedFile>, BTreeMap<String, ThemeRef>) {
    let names = unique_slugs(doc.ui_themes.iter().map(|t| t.name.as_str()));
    let mut files = Vec::new();
    let mut refs = BTreeMap::new();
    for (t, name) in doc.ui_themes.iter().zip(names) {
        let Ok(id) = ctx.id::<AssetId>("asset", t.id.as_str()) else {
            continue;
        };
        let at = source("", t.id.as_str(), "");
        let text = match write_theme(&theme(t, assets, &at, ctx)) {
            Ok(text) => text,
            Err(e) => {
                ctx.report(entry(
                    Severity::Blocked,
                    C,
                    source("", t.id.as_str(), ""),
                    "theme",
                    format!("the lowered theme is invalid ({e}); it is not written"),
                ));
                continue;
            }
        };
        files.push(PlannedFile {
            path: format!("{}/ui/{name}.theme.ron", ctx.opts.dest),
            content: PlannedContent::Text(text),
            asset: Some(PlannedAsset { id, settings: None }),
            origin: Some(t.id.as_str().to_owned()),
        });
        let classes = t.classes.keys().cloned().collect();
        refs.insert(t.id.as_str().to_owned(), ThemeRef { id, classes });
    }
    (files, refs)
}

fn theme(t: &IxUiTheme, assets: &Assets<'_>, at: &SourceRef, ctx: &mut Ctx<'_>) -> Theme {
    Theme {
        classes: t
            .classes
            .iter()
            .map(|(k, c)| (k.clone(), class(c, assets, at, ctx)))
            .collect(),
    }
}

fn class(c: &IxUiThemeClass, assets: &Assets<'_>, at: &SourceRef, ctx: &mut Ctx<'_>) -> ThemeClass {
    let mut s = |s: &IxUiStyle| style(s, assets, at, ctx);
    ThemeClass {
        base: s(&c.base),
        hover: s(&c.hover),
        pressed: s(&c.pressed),
        disabled: s(&c.disabled),
        focused: s(&c.focused),
    }
}

fn rgba(c: [f64; 4]) -> [f32; 4] {
    c.map(|v| v.clamp(0.0, 1.0) as f32)
}

fn style(s: &IxUiStyle, assets: &Assets<'_>, at: &SourceRef, ctx: &mut Ctx<'_>) -> UiStyle {
    UiStyle {
        font: s.font.as_ref().and_then(|f| font(f, assets, at, ctx)),
        background: s.background.map(|c| Background::Solid(rgba(c))),
        border: s.border_width.map(|w| Border {
            width: w.clamp(0.0, 1024.0) as f32,
            color: rgba(s.border_color.unwrap_or([1.0; 4])),
            blend: s.border_blend.unwrap_or(false),
        }),
        radius: s.radius.map(|r| r.map(|v| v.max(0.0) as f32)),
        font_size: s.font_size.map(|v| v.clamp(1.0, 1024.0) as f32),
        color: s.color.map(rgba),
        text_outline: s.text_outline.map(|o| TextOutline {
            width: o.width.clamp(0.0, f64::from(MAX_TEXT_OUTLINE)) as f32,
            color: rgba(o.color),
        }),
        text_shadow: s.text_shadow.map(|sh| TextShadow {
            offset: sh.offset.map(|v| v.clamp(-1024.0, 1024.0) as f32),
            color: rgba(sh.color),
            outline: sh.outline.clamp(0.0, f64::from(MAX_TEXT_OUTLINE)) as f32,
        }),
        line_spacing: s
            .line_spacing
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(-1024.0, 1024.0) as f32),
        ..UiStyle::default()
    }
}

/// The font asset a style names, else reported (the default font draws; since 1.53).
fn font(f: &IxId, assets: &Assets<'_>, at: &SourceRef, ctx: &mut Ctx<'_>) -> Option<AssetRef> {
    let Some(id) = assets.plain(ctx, f.as_str()) else {
        ctx.report(
            entry(
                Severity::Dropped,
                C,
                at.clone(),
                "font",
                format!("font {f} is not an asset in the document"),
            )
            .with_fallback("the default font"),
        );
        return None;
    };
    Some(AssetRef::Asset { id, sub: None })
}

/// The components of one element.
pub(crate) fn element(
    e: &IxUiElement,
    scope: UiScope<'_>,
    refs: &Refs<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let mut out: Vec<Named> = vec![named(node(e, scope))];
    if e.root {
        out.push(named(refs.ui_root));
    }
    let tint = e
        .style
        .as_ref()
        .and_then(|s| s.background)
        .map_or(WHITE, rgba);
    let material = e
        .material
        .as_ref()
        .and_then(|m| box_material(m, tint, refs, at, ctx));
    match (&e.widget, &material) {
        // The material draws the picture as its `TEXTURE` (Godot's `TextureRect` with a shader).
        (IxUiWidget::Image { .. }, Some(_)) => {}
        _ => out.extend(widget(&e.widget, refs.assets, at, ctx)),
    }
    let material = material.map(|mut m| {
        if let (Background::Material { texture, .. }, IxUiWidget::Image { image: Some(i), .. }) =
            (&mut m, &e.widget)
        {
            *texture = picture(i, refs.assets, at, ctx).map(|id| AssetRef::Asset { id, sub: None });
        }
        m
    });
    match (&e.style, material) {
        (Some(s), Some(m)) => out.push(named(UiStyle {
            background: Some(m),
            ..style(s, refs.assets, at, ctx)
        })),
        (Some(s), None) => out.push(named(style(s, refs.assets, at, ctx))),
        (None, Some(m)) => out.push(named(UiStyle {
            background: Some(m),
            ..UiStyle::default()
        })),
        (None, None) => {}
    }
    if let Some(t) = themed(e, scope, refs.themes, at, ctx) {
        out.push(named(t));
    }
    if let Some(mode) = e.focus {
        out.push(named(UiFocus {
            mode: focus_mode(mode),
            ..UiFocus::default()
        }));
    }
    Lowered::Mapped(out)
}

/// The background a box's material gives (since 1.46): the lowered `Ui` material tinted by the
/// box's own colour (a `ColorRect`'s `color`, Godot's `COLOR` on entry); `None`, reported, when
/// it isn't lowered.
fn box_material(
    m: &IxId,
    tint: [f32; 4],
    refs: &Refs<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Option<Background> {
    let Some(material) = refs.materials.get(m.as_str()).cloned() else {
        ctx.report(entry(
            Severity::Dropped,
            ReportCategory::Component,
            at.clone(),
            "ui_material",
            format!("the box's material {m} isn't in the document; the box keeps its style"),
        ));
        return None;
    };
    Some(Background::Material {
        material,
        texture: None,
        tint,
    })
}

fn focus_mode(m: IxUiFocusMode) -> FocusMode {
    match m {
        IxUiFocusMode::All => FocusMode::All,
        IxUiFocusMode::Click => FocusMode::Click,
        IxUiFocusMode::None => FocusMode::None,
    }
}

fn edges(v: [f64; 4]) -> Edges {
    let f = |x: f64| x as f32;
    Edges {
        left: f(v[0]),
        top: f(v[1]),
        right: f(v[2]),
        bottom: f(v[3]),
    }
}

fn node(e: &IxUiElement, scope: UiScope<'_>) -> UiNode {
    let (layout, gap) = layout(&e.layout);
    let mut n = UiNode {
        layout,
        gap,
        padding: edges(e.padding.map(|p| p.max(0.0))),
        visible: e.visible,
        clip: e.clip,
        z: e.z,
        pointer: pointer(e.pointer),
        render: e.render.map(render).unwrap_or_default(),
        modulate: e.modulate.map_or(WHITE, multiply),
        self_modulate: e.self_modulate.map_or(WHITE, multiply),
        blend: match e.blend {
            IxUiBlend::Mix => UiBlend::Mix,
            IxUiBlend::Add => UiBlend::Add,
            IxUiBlend::Subtract => UiBlend::Subtract,
        },
        ..UiNode::default()
    };
    match &e.placement {
        IxUiPlacement::Anchored {
            anchors,
            offsets,
            grow_h,
            grow_v,
            min_size,
        } => {
            n.position = Position::Anchored(anchored(*anchors, *offsets, *grow_h, *grow_v));
            (n.min_width, n.min_height) = (min_px(min_size[0]), min_px(min_size[1]));
        }
        IxUiPlacement::InFlow {
            min_size,
            expand_h,
            expand_v,
            align_h,
            align_v,
        } => {
            n.align_h = slot_align(*align_h);
            n.align_v = slot_align(*align_v);
            (n.min_width, n.min_height) = (min_px(min_size[0]), min_px(min_size[1]));
            n.grow = match scope.parent_layout {
                Some(IxUiLayout::Row { .. }) if *expand_h => 1.0,
                Some(IxUiLayout::Column { .. }) if *expand_v => 1.0,
                _ => 0.0,
            };
        }
    }
    n
}

/// A minimum length: pixels when positive, else none.
fn min_px(v: f64) -> Length {
    match v > 0.0 {
        true => Length::Px(v as f32),
        false => Length::Auto,
    }
}

/// A slot alignment: `Fill` is the parent's placement.
fn slot_align(a: IxUiAlign) -> Align {
    match a {
        IxUiAlign::Fill => Align::Stretch,
        IxUiAlign::Start => Align::Start,
        IxUiAlign::Center => Align::Center,
        IxUiAlign::End => Align::End,
    }
}

fn anchored(anchors: [f64; 4], offsets: [f64; 4], h: IxUiGrow, v: IxUiGrow) -> Anchored {
    let a = anchors.map(|x| x.clamp(0.0, 1.0));
    let grow = |g: IxUiGrow| match g {
        IxUiGrow::Begin => Grow::Begin,
        IxUiGrow::End => Grow::End,
        IxUiGrow::Both => Grow::Both,
    };
    Anchored {
        anchors: edges([a[0], a[1], a[2].max(a[0]), a[3].max(a[1])]),
        offsets: edges(offsets),
        grow_h: grow(h),
        grow_v: grow(v),
    }
}

fn layout(l: &IxUiLayout) -> (Layout, [f32; 2]) {
    let gap = |g: f64| g.max(0.0) as f32;
    let flex = |direction| {
        Layout::Flex(Flex {
            direction,
            ..Flex::default()
        })
    };
    match l {
        IxUiLayout::Free | IxUiLayout::Stack => (Layout::Stack, [0.0; 2]),
        IxUiLayout::Row { gap: g } => (flex(Direction::Row), [gap(*g); 2]),
        IxUiLayout::Column { gap: g } => (flex(Direction::Column), [gap(*g); 2]),
        IxUiLayout::Grid { columns, gap: g } => {
            let n = (*columns).clamp(1, concordia_ui::MAX_TRACKS as u32) as usize;
            let grid = Grid {
                columns: vec![Track::Auto; n],
                ..Grid::default()
            };
            (Layout::Grid(grid), [gap(g[0]), gap(g[1])])
        }
        IxUiLayout::Center => (
            Layout::Flex(Flex {
                justify: Justify::Center,
                align_items: Align::Center,
                ..Flex::default()
            }),
            [0.0; 2],
        ),
    }
}

/// Godot's pass (handle, then let the parent see it too) is the engine's Auto.
/// An element's render transform, its pivot in pixels (Godot's `pivot_offset`).
fn render(r: IxUiRender) -> RenderTransform {
    RenderTransform {
        scale: r.scale.map(|v| v as f32),
        angle: r.angle as f32,
        pivot: [0.0; 2],
        pivot_offset: r.pivot_offset.map(|v| v as f32),
        ..RenderTransform::default()
    }
}

/// A colour multiply, clamped to what `UiNode` takes.
fn multiply(c: [f64; 4]) -> [f32; 4] {
    c.map(|v| (v as f32).clamp(0.0, MAX_MODULATE))
}

fn pointer(p: IxUiPointer) -> PointerFilter {
    match p {
        IxUiPointer::Stop => PointerFilter::Stop,
        IxUiPointer::Ignore => PointerFilter::Ignore,
        IxUiPointer::Pass => PointerFilter::Auto,
    }
}

fn widget(w: &IxUiWidget, assets: &Assets<'_>, at: &SourceRef, ctx: &mut Ctx<'_>) -> Vec<Named> {
    match w {
        IxUiWidget::None => Vec::new(),
        IxUiWidget::Text(t) => vec![named(text(t, at, ctx))],
        IxUiWidget::Button(t) => vec![named(UiButton::default()), named(text(t, at, ctx))],
        IxUiWidget::Image {
            image,
            mode,
            expand,
        } => image_widget(image.as_ref(), *mode, assets, at, ctx)
            .map(|i| UiImage {
                expand: image_expand(*expand),
                ..i
            })
            .map(named)
            .into_iter()
            .collect(),
        IxUiWidget::NinePatch(n) => match picture(&n.image, assets, at, ctx) {
            Some(id) => vec![named(nine_patch(n, id))],
            None => Vec::new(),
        },
        IxUiWidget::Progress { value, min, max } => {
            vec![named(bar_range(*value, *min, *max))]
        }
        IxUiWidget::TextureProgress(p) => vec![named(texture_progress(p, assets, at, ctx))],
        IxUiWidget::ImageButton {
            image,
            mode,
            states,
        } => {
            let mut out = vec![named(UiButton::default())];
            if let Some(mut img) = image_widget(image.as_ref(), *mode, assets, at, ctx) {
                img.states = image_states(states, assets, at, ctx);
                out.push(named(img));
            }
            out
        }
        IxUiWidget::Scroll {
            horizontal,
            vertical,
            offset,
        } => vec![named(UiScroll {
            offset: offset.map(|v| if v.is_finite() { v as f32 } else { 0.0 }),
            horizontal: scroll_bar(*horizontal),
            vertical: scroll_bar(*vertical),
            ..UiScroll::default()
        })],
        IxUiWidget::Tabs {
            selected,
            titles,
            styles,
        } => {
            let mut look = |l: &IxUiTabLook| TabLook {
                style: style(&l.style, assets, at, ctx),
                image: l
                    .image
                    .as_ref()
                    .and_then(|n| Some(nine_patch(n, picture(&n.image, assets, at, ctx)?))),
                padding: l.padding.map(|p| {
                    let [l, t, r, b] = p.map(|v| match v.is_finite() {
                        true => v.clamp(0.0, 1024.0) as f32,
                        false => 0.0,
                    });
                    Edges::new(l, t, r, b)
                }),
            };
            vec![named(UiTabs {
                selected: *selected,
                titles: titles.clone(),
                styles: TabStyles {
                    selected: look(&styles.selected),
                    unselected: look(&styles.unselected),
                    hovered: look(&styles.hovered),
                },
            })]
        }
        IxUiWidget::Dropdown {
            options,
            selected,
            icons,
        } => vec![named(dropdown(options, *selected, icons, assets, at, ctx))],
        IxUiWidget::SpinBox {
            value,
            min,
            max,
            step,
            prefix,
            suffix,
        } => {
            let spin = spin_box([*value, *min, *max, *step], prefix, suffix);
            let text = UiTextBox {
                text: spin.format(spin.value),
                ..UiTextBox::default()
            };
            vec![named(spin), named(text)]
        }
    }
}

fn image_expand(e: IxUiImageExpand) -> ImageExpand {
    match e {
        IxUiImageExpand::Keep => ImageExpand::Keep,
        IxUiImageExpand::Ignore => ImageExpand::Ignore,
        IxUiImageExpand::FitWidth => ImageExpand::FitWidth,
        IxUiImageExpand::FitWidthProportional => ImageExpand::FitWidthProportional,
        IxUiImageExpand::FitHeight => ImageExpand::FitHeight,
        IxUiImageExpand::FitHeightProportional => ImageExpand::FitHeightProportional,
    }
}

/// A picture box (none: no picture, or one that isn't an asset).
fn image_widget(
    image: Option<&IxId>,
    mode: IxUiImageMode,
    assets: &Assets<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Option<UiImage> {
    let id = picture(image?, assets, at, ctx)?;
    Some(UiImage {
        image: AssetRef::Asset { id, sub: None },
        region: None,
        mode: image_mode(mode),
        expand: ImageExpand::Keep,
        tint: [1.0; 4],
        flip_h: false,
        flip_v: false,
        states: ImageStates::default(),
    })
}

/// A button's per-state pictures (one that isn't an asset is reported and left out).
fn image_states(
    s: &IxUiImageStates,
    assets: &Assets<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> ImageStates {
    let mut one = |i: &Option<IxId>| {
        let id = picture(i.as_ref()?, assets, at, ctx)?;
        Some(AssetRef::Asset { id, sub: None })
    };
    ImageStates {
        hovered: one(&s.hovered),
        pressed: one(&s.pressed),
        disabled: one(&s.disabled),
        focused: one(&s.focused),
    }
}

/// A dropdown: its options (at most as many icons; an icon that isn't an asset is reported and
/// left out) and a selection inside them.
fn dropdown(
    options: &[String],
    selected: Option<u32>,
    icons: &[Option<IxId>],
    assets: &Assets<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> UiDropdown {
    let icons = icons
        .iter()
        .take(options.len())
        .map(|icon| {
            let id = picture(icon.as_ref()?, assets, at, ctx)?;
            Some(AssetRef::Asset { id, sub: None })
        })
        .collect();
    UiDropdown {
        options: options.to_vec(),
        selected: selected.filter(|&i| (i as usize) < options.len()),
        icons,
        ..UiDropdown::default()
    }
}

/// A spin box from `[value, min, max, step]`: ordered, finite, the value inside, a positive step
/// whose decimals are shown (at most 6).
fn spin_box(v: [f64; 4], prefix: &str, suffix: &str) -> UiSpinBox {
    let [value, min, max, step] = v.map(|x| if x.is_finite() { x as f32 } else { 0.0 });
    let (lo, hi) = (min.min(max), max.max(min));
    let hi = if hi > lo { hi } else { lo + 1.0 };
    let step = if step > 0.0 { step } else { 1.0 };
    let decimals = (0..=6u32)
        .find(|&d| {
            let scaled = f64::from(step) * 10f64.powi(d as i32);
            (scaled - scaled.round()).abs() < 1e-4
        })
        .unwrap_or(6);
    let clip = |t: &str| {
        t.chars()
            .take(MAX_AFFIX)
            .filter(|c| !c.is_control())
            .collect()
    };
    UiSpinBox {
        value: value.clamp(lo, hi),
        min: lo,
        max: hi,
        step,
        decimals,
        prefix: clip(prefix),
        suffix: clip(suffix),
    }
}

/// A bar's value range, ordered and with the value inside it (other fields the defaults).
fn bar_range(value: f64, min: f64, max: f64) -> UiProgress {
    let (lo, hi) = (min.min(max) as f32, max.max(min) as f32);
    UiProgress {
        value: (value as f32).clamp(lo, hi),
        min: lo,
        max: hi,
        ..UiProgress::default()
    }
}

/// A picture bar: its pictures (one that isn't an asset is reported and left out), fill mode,
/// tint and radial sweep; no solid track or bar.
fn texture_progress(
    p: &IxUiTextureProgress,
    assets: &Assets<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> UiProgress {
    let mut picture_ref = |image: &Option<IxId>| {
        let id = picture(image.as_ref()?, assets, at, ctx)?;
        Some(AssetRef::Asset { id, sub: None })
    };
    let (under, progress, over) = (
        picture_ref(&p.under),
        picture_ref(&p.progress),
        picture_ref(&p.over),
    );
    let sweep = p.radial_sweep_deg as f32;
    UiProgress {
        fill: fill_mode(p.fill),
        radial: RadialFill {
            start_deg: if p.radial_start_deg.is_finite() {
                p.radial_start_deg as f32
            } else {
                0.0
            },
            sweep_deg: if sweep.is_finite() && sweep > 0.0 {
                sweep.min(360.0)
            } else {
                360.0
            },
            ..RadialFill::default()
        },
        under,
        progress,
        over,
        track: None,
        bar: None,
        tint: rgba(p.tint),
        ..bar_range(p.value, p.min, p.max)
    }
}

/// Godot's and the engine's fill modes share their order.
fn fill_mode(f: IxUiFill) -> FillMode {
    match f {
        IxUiFill::LeftToRight => FillMode::LeftToRight,
        IxUiFill::RightToLeft => FillMode::RightToLeft,
        IxUiFill::TopToBottom => FillMode::TopToBottom,
        IxUiFill::BottomToTop => FillMode::BottomToTop,
        IxUiFill::Clockwise => FillMode::Clockwise,
        IxUiFill::CounterClockwise => FillMode::CounterClockwise,
        IxUiFill::BilinearH => FillMode::BilinearH,
        IxUiFill::BilinearV => FillMode::BilinearV,
        IxUiFill::ClockwiseAndCounter => FillMode::ClockwiseAndCounter,
    }
}

fn scroll_bar(b: IxUiScrollBar) -> ScrollBar {
    match b {
        IxUiScrollBar::Auto => ScrollBar::Auto,
        IxUiScrollBar::Always => ScrollBar::Always,
        IxUiScrollBar::Never => ScrollBar::Never,
    }
}

/// The image asset a picture names, else reported (the box draws empty).
fn picture(
    image: &IxId,
    assets: &Assets<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Option<AssetId> {
    let id = assets.plain(ctx, image.as_str());
    if id.is_none() {
        ctx.report(
            entry(
                Severity::Approximated,
                C,
                at.clone(),
                "image",
                format!("picture {image} is not an asset in the document"),
            )
            .with_fallback("an empty box"),
        );
    }
    id
}

fn nine_patch(n: &IxUiNinePatch, id: AssetId) -> UiNinePatch {
    let px = |v: f64| v.clamp(0.0, f64::from(u32::MAX)) as u32;
    let axis = |tile: bool| match tile {
        true => AxisStretch::Tile,
        false => AxisStretch::Stretch,
    };
    UiNinePatch {
        image: AssetRef::Asset { id, sub: None },
        region: n
            .region
            .filter(|r| r[2] > 0.0 && r[3] > 0.0)
            .map(|r| r.map(px)),
        margins: n.margins.map(px),
        axis_h: axis(n.tile_h),
        axis_v: axis(n.tile_v),
        draw_center: n.draw_center,
        tint: n.tint.map(|c| c.max(0.0) as f32),
    }
}

fn text(t: &IxUiText, at: &SourceRef, ctx: &mut Ctx<'_>) -> UiText {
    let runs = match t.runs.is_empty() {
        true => vec![TextRun {
            text: t.text.clone(),
            ..TextRun::default()
        }],
        false => t.runs.iter().map(|r| run(r, at, ctx)).collect(),
    };
    UiText {
        runs,
        align: match t.align {
            IxUiTextAlign::Start => TextAlign::Start,
            IxUiTextAlign::Center => TextAlign::Center,
            IxUiTextAlign::End => TextAlign::End,
            IxUiTextAlign::Justify => TextAlign::Justify,
        },
        valign: match t.valign {
            IxUiTextVAlign::Top => VAlign::Top,
            IxUiTextVAlign::Center => VAlign::Center,
            IxUiTextVAlign::Bottom => VAlign::Bottom,
        },
        wrap: match t.wrap {
            true => Wrap::Word,
            false => Wrap::None,
        },
        ..UiText::default()
    }
}

/// Weight of a bold run.
const BOLD: f32 = 700.0;

/// One styled run; a link draws as its text (the engine's text has no link action).
fn run(r: &IxUiTextRun, at: &SourceRef, ctx: &mut Ctx<'_>) -> TextRun {
    if let Some(link) = &r.link {
        ctx.report(entry(
            Severity::Approximated,
            C,
            at.clone(),
            "text_link",
            format!("link `{link}` draws as its styled text; the engine's text has no link action"),
        ));
    }
    TextRun {
        text: r.text.clone(),
        size: r.size.map(|v| v.clamp(1.0, 1024.0) as f32),
        weight: r.bold.then_some(BOLD),
        italic: r.italic.then_some(true),
        color: r.color.map(rgba),
        underline: r.underline,
        strikethrough: r.strikethrough,
        effects: r.effects.iter().map(text_effect).collect(),
        ..TextRun::default()
    }
}

/// An interchange text effect as the engine's (M21 21.43).
fn text_effect(e: &IxUiTextEffect) -> TextEffect {
    let f = |v: f64| v as f32;
    match *e {
        IxUiTextEffect::Wave {
            amplitude,
            frequency,
            wavelength,
        } => TextEffect::Wave {
            amplitude: f(amplitude),
            frequency: f(frequency),
            wavelength: f(wavelength),
        },
        IxUiTextEffect::Tornado {
            radius,
            frequency,
            wavelength,
        } => TextEffect::Tornado {
            radius: f(radius),
            frequency: f(frequency),
            wavelength: f(wavelength),
        },
        IxUiTextEffect::Shake { level, rate } => TextEffect::Shake {
            level: f(level),
            rate: f(rate),
        },
        IxUiTextEffect::Rainbow {
            frequency,
            wavelength,
            saturation,
            value,
        } => TextEffect::Rainbow {
            frequency: f(frequency),
            wavelength: f(wavelength),
            saturation: f(saturation),
            value: f(value),
        },
        IxUiTextEffect::Pulse { frequency, color } => TextEffect::Pulse {
            frequency: f(frequency),
            color: rgba(color),
        },
        IxUiTextEffect::Fade { start, length } => TextEffect::Fade { start, length },
    }
}

fn image_mode(m: IxUiImageMode) -> ImageMode {
    match m {
        IxUiImageMode::Scale => ImageMode::Scale,
        IxUiImageMode::Tile => ImageMode::Tile,
        IxUiImageMode::Keep => ImageMode::Keep,
        IxUiImageMode::KeepCentered => ImageMode::KeepCentered,
        IxUiImageMode::KeepAspect => ImageMode::KeepAspect,
        IxUiImageMode::KeepAspectCentered => ImageMode::KeepAspectCentered,
        IxUiImageMode::KeepAspectCovered => ImageMode::KeepAspectCovered,
    }
}

/// The inherited theme, when it styles the element's class.
fn themed(
    e: &IxUiElement,
    scope: UiScope<'_>,
    themes: &BTreeMap<String, ThemeRef>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Option<UiThemed> {
    let id = scope.theme?;
    let Some(t) = themes.get(id.as_str()) else {
        if e.theme.as_ref() == Some(id) {
            ctx.report(entry(
                Severity::Dropped,
                C,
                at.clone(),
                "theme",
                format!("theme {id} is not in the document; the engine's default look applies"),
            ));
        }
        return None;
    };
    t.classes.contains(&e.class).then(|| UiThemed {
        theme: AssetRef::Asset {
            id: t.id,
            sub: None,
        },
        class: e.class.clone(),
    })
}
