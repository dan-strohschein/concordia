//! 3D text's layout (M21 21.19, ADR-0444): `TextRender` text shaped by the UI's [`shape`] and
//! rasterized into a [`GlyphAtlas`] at its resolution: the UI's own text path, behind the
//! renderers' `TextLayout`. Pages leave as white RGBA with coverage in alpha.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use concordia_assets::{TextureData, TextureFormat};
use concordia_render_types::HorizontalAlign;
use concordia_render_types::sprite::{GlyphPage, GlyphQuad, TextGlyphs, TextLayout};

use crate::atlas::GlyphAtlas;
use crate::fonts::{NoFonts, UiFonts};
use crate::style::ResolvedStyle;
use crate::text::shape;
use crate::widgets::{TextAlign, TextRun, UiText, Wrap};

/// The most layouts remembered (cleared past it).
const MAX_CACHED: usize = 256;

/// A layout's cache key: the text, its resolution's bits, alignment and outline's bits.
type Key = (String, u32, HorizontalAlign, u32);

/// Shapes and rasterizes 3D text with the built-in fonts; thread-safe.
#[derive(Debug, Default)]
pub struct WorldText {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    fonts: UiFonts,
    atlas: GlyphAtlas,
    layouts: HashMap<Key, TextGlyphs>,
    pages: BTreeMap<u32, GlyphPage>,
}

impl WorldText {
    /// A layout with its own atlas.
    pub fn new() -> Self {
        Self::default()
    }
}

impl TextLayout for WorldText {
    fn layout(
        &self,
        text: &str,
        resolution: f32,
        align: HorizontalAlign,
        outline: f32,
    ) -> Result<TextGlyphs, String> {
        if !(resolution.is_finite() && resolution > 0.0) {
            return Err(format!("text resolution {resolution} must be above 0"));
        }
        if !(outline.is_finite() && outline >= 0.0) {
            return Err(format!("text outline {outline} must be 0 or more"));
        }
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "the 3D text layout was poisoned".to_owned())?;
        let key = (
            text.to_owned(),
            resolution.to_bits(),
            align,
            outline.to_bits(),
        );
        let mut glyphs = match inner.layouts.get(&key) {
            Some(hit) => hit.clone(),
            None => {
                let made = inner.shaped(text, resolution, align, outline);
                if inner.layouts.len() >= MAX_CACHED {
                    inner.layouts.clear();
                }
                inner.layouts.insert(key, made.clone());
                made
            }
        };
        glyphs.pages = inner.pages_of(&glyphs.glyphs);
        Ok(glyphs)
    }
}

impl Inner {
    /// `text` shaped at `resolution` pixels per em into glyph quads (no pages yet), each mask
    /// dilated by `outline` pixels.
    fn shaped(
        &mut self,
        text: &str,
        resolution: f32,
        align: HorizontalAlign,
        outline: f32,
    ) -> TextGlyphs {
        let ui = UiText {
            runs: vec![TextRun {
                text: text.to_owned(),
                ..TextRun::default()
            }],
            align: match align {
                HorizontalAlign::Left => TextAlign::Start,
                HorizontalAlign::Center => TextAlign::Center,
                HorizontalAlign::Right => TextAlign::End,
            },
            wrap: Wrap::None,
            ..UiText::default()
        };
        let style = ResolvedStyle {
            font_size: resolution,
            ..ResolvedStyle::default()
        };
        let block = shape(&mut self.fonts, &mut NoFonts, &ui, &style, None, None);
        let glyphs = block
            .glyphs
            .iter()
            .filter_map(|g| {
                let font = block.fonts.get(g.font as usize)?;
                let (slot, rect, uv) =
                    self.atlas
                        .outlined_quad(font, g.id, g.size, [g.x, g.y], outline)?;
                Some(GlyphQuad {
                    rect,
                    uv,
                    page: slot.page,
                })
            })
            .collect();
        TextGlyphs {
            glyphs,
            pages: Vec::new(),
            width: block.width,
            height: block.height,
        }
    }

    /// The pages `glyphs` read, as textures (converted again only when a page changed).
    fn pages_of(&mut self, glyphs: &[GlyphQuad]) -> Vec<GlyphPage> {
        let used: std::collections::BTreeSet<u32> = glyphs.iter().map(|g| g.page).collect();
        used.into_iter()
            .filter_map(|page| self.page(page))
            .collect()
    }

    /// Atlas page `page` as a texture, cached by its generation.
    fn page(&mut self, page: u32) -> Option<GlyphPage> {
        let atlas = self.atlas.pages().get(page as usize)?;
        if let Some(cached) = self.pages.get(&page)
            && cached.generation == atlas.generation
        {
            return Some(cached.clone());
        }
        let made = GlyphPage {
            page,
            generation: atlas.generation,
            texture: Arc::new(TextureData {
                width: atlas.width,
                height: atlas.height,
                format: TextureFormat::Rgba8Linear,
                mips: vec![coverage_rgba(&atlas.pixels)],
            }),
        };
        self.pages.insert(page, made.clone());
        Some(made)
    }
}

/// White pixels with `coverage` as alpha.
fn coverage_rgba(coverage: &[u8]) -> Vec<u8> {
    coverage.iter().flat_map(|&c| [255, 255, 255, c]).collect()
}
