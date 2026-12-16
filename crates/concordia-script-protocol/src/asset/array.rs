//! Texture arrays (M21 21.40, ADR-0455; mips since 21.44, ADR-0459; Unreal's `UTexture2DArray`,
//! Godot's `Texture2DArray.create_from_images`): layers of one size and format, packed into one
//! 2D texture so materials sample them through the ordinary bindless table. Layers stack top to
//! bottom, each between a gutter of `gutter` rows above (its last rows) and below (its first
//! rows), so filtering wraps vertically inside a layer exactly. The gutter is 2^(mips − 1) rows
//! and every layer starts on a multiple of it, so a plain 2 × 2 box mip chain of the packed image
//! is each layer's own chain with a gutter of at least one row at the smallest mip. A material
//! reads layer `l` with `sample_layer(cx.d, p.<name>, p.<name>_layout, uv, l)`; `<name>_layout`
//! holds (layers, rows per layer, gutter rows, mips).

use super::{Param, PixelFormat, TextureImage};

/// The most layers an array holds.
pub const MAX_LAYERS: u32 = 256;
/// The most mip levels an array gets (mip 0 included).
pub const MAX_ARRAY_MIPS: u32 = 8;

/// How a texture array is packed (the material's `<name>_layout`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrayLayout {
    /// How many layers.
    pub layers: u32,
    /// Rows per layer (the layers' height).
    pub rows: u32,
    /// Gutter rows above and below each layer.
    pub gutter: u32,
    /// Mip levels (mip 0 included).
    pub mips: u32,
}

impl ArrayLayout {
    /// The layout of `layers`, which must share one size and format (1 to [`MAX_LAYERS`]).
    pub fn of(layers: &[TextureImage]) -> Result<Self, String> {
        let first = layers
            .first()
            .ok_or("a texture array needs at least one layer")?;
        let count = u32::try_from(layers.len())
            .ok()
            .filter(|n| *n <= MAX_LAYERS)
            .ok_or_else(|| format!("{} layers; at most {MAX_LAYERS}", layers.len()))?;
        let row = first.width as usize * first.format.bytes_per_pixel();
        if row == 0 || first.height == 0 {
            return Err("layers must not be empty".to_owned());
        }
        for (i, layer) in layers.iter().enumerate() {
            check_layer(i, layer, first, row * first.height as usize)?;
        }
        let mips = array_mips(first.width, first.height, first.format);
        let layout = Self {
            layers: count,
            rows: first.height,
            gutter: 1 << (mips - 1),
            mips,
        };
        layout.height().map(|_| layout)
    }

    /// The layout of a volume [`TextureArray::pack_volume`] packed, from the packed image's size
    /// (M21 21.59; Unreal's pseudo volume texture): square slices `width` texels a side, each
    /// between one-row gutters, one mip.
    pub fn volume(width: u32, height: u32) -> Result<Self, String> {
        let stride = width
            .checked_add(2)
            .filter(|_| width > 0)
            .ok_or("a volume's slices must not be empty")?;
        if height == 0 || !height.is_multiple_of(stride) {
            return Err(format!(
                "a {width}×{height} image isn't a packed volume (square {width}-texel slices \
                 with one-row gutters stack to a multiple of {stride} rows)"
            ));
        }
        Ok(Self {
            layers: height / stride,
            rows: width,
            gutter: 1,
            mips: 1,
        })
    }

    /// Rows from one layer's start to the next.
    pub fn stride(&self) -> u32 {
        self.rows + 2 * self.gutter
    }

    /// The packed image's height.
    pub fn height(&self) -> Result<u32, String> {
        self.layers
            .checked_mul(self.stride())
            .filter(|h| *h <= super::MAX_TEXTURE_SIZE)
            .ok_or_else(|| {
                format!(
                    "{} layers of {} rows (gutters {}) are taller than {}",
                    self.layers,
                    self.rows,
                    self.gutter,
                    super::MAX_TEXTURE_SIZE
                )
            })
    }

    /// The parameters that bind texture `reference` (an array with this layout) to a material's
    /// array parameter `name`: the texture and `<name>_layout`.
    pub fn params(&self, name: &str, reference: &str) -> Vec<Param> {
        let layout = [self.layers, self.rows, self.gutter, self.mips].map(|v| v as f32);
        vec![
            Param::texture(name, reference),
            Param::vector(layout_name(name), &layout),
        ]
    }
}

/// A packed texture array: its mip-0 image and layout (the host makes the mips).
#[derive(Debug, Clone, PartialEq)]
pub struct TextureArray {
    /// The packed image (`layers × (rows + 2 × gutter)` rows).
    pub image: TextureImage,
    /// How it is packed.
    pub layout: ArrayLayout,
}

impl TextureArray {
    /// Packs `layers`, which must share one size and format (1 to [`MAX_LAYERS`]).
    pub fn pack(layers: &[TextureImage]) -> Result<Self, String> {
        Self::packed(layers, ArrayLayout::of(layers)?)
    }

    /// Packs `slices` as a volume (M21 21.59): square, one size and format, each between
    /// one-row gutters and with no mips, so [`ArrayLayout::volume`] reads the layout back from
    /// the packed image's size alone.
    pub fn pack_volume(slices: &[TextureImage]) -> Result<Self, String> {
        let layout = ArrayLayout {
            gutter: 1,
            mips: 1,
            ..ArrayLayout::of(slices)?
        };
        if slices[0].width != slices[0].height {
            return Err(format!(
                "volume slices must be square, not {}×{}",
                slices[0].width, slices[0].height
            ));
        }
        layout.height()?;
        Self::packed(slices, layout)
    }

    fn packed(layers: &[TextureImage], layout: ArrayLayout) -> Result<Self, String> {
        let first = &layers[0];
        let row = first.width as usize * first.format.bytes_per_pixel();
        let (height, gutter) = (layout.rows as usize, layout.gutter as usize);
        let mut bytes = Vec::with_capacity(layers.len() * (height + 2 * gutter) * row);
        for layer in layers {
            let rows = |r: usize| &layer.bytes[r * row..(r + 1) * row];
            (0..gutter).for_each(|g| bytes.extend_from_slice(rows(wrap(g, gutter, height))));
            bytes.extend_from_slice(&layer.bytes);
            (0..gutter).for_each(|g| bytes.extend_from_slice(rows(g % height)));
        }
        Ok(Self {
            image: TextureImage {
                width: first.width,
                height: layout.height()?,
                format: first.format,
                bytes,
            },
            layout,
        })
    }

    /// The parameters that bind texture `reference` (this array, made) to a material's array
    /// parameter `name`: the texture and `<name>_layout`.
    pub fn params(&self, name: &str, reference: &str) -> Vec<Param> {
        self.layout.params(name, reference)
    }
}

/// The layer row the `g`-th of `gutter` rows above it repeats: its last rows, wrapped.
fn wrap(g: usize, gutter: usize, height: usize) -> usize {
    (height * gutter + g - gutter) % height
}

/// Mip levels for layers `width` × `rows` of `format`: halving while both stay whole and the
/// gutters (2^(mips − 1) rows each side) stay within an eighth of a layer; HDR layers get one
/// (the texture pipeline makes no HDR mips).
pub fn array_mips(width: u32, rows: u32, format: PixelFormat) -> u32 {
    if format == PixelFormat::Rgba16Float {
        return 1;
    }
    let mut mips = 1;
    while mips < MAX_ARRAY_MIPS {
        let step = 1u32 << mips;
        let gutter = step;
        let whole = width.is_multiple_of(step) && rows.is_multiple_of(step);
        if !whole || 2 * gutter > rows / 4 {
            break;
        }
        mips += 1;
    }
    mips
}

/// The name of an array parameter's layout parameter.
pub fn layout_name(name: &str) -> String {
    format!("{name}_layout")
}

/// Checks layer `i` matches the first layer's size and format and holds `len` bytes.
fn check_layer(
    i: usize,
    layer: &TextureImage,
    first: &TextureImage,
    len: usize,
) -> Result<(), String> {
    if (layer.width, layer.height, layer.format) != (first.width, first.height, first.format) {
        return Err(format!(
            "layer {i} is {}×{} {:?}; every layer must be {}×{} {:?}",
            layer.width, layer.height, layer.format, first.width, first.height, first.format
        ));
    }
    if layer.bytes.len() != len {
        return Err(format!(
            "layer {i} has {} bytes; {len} expected",
            layer.bytes.len()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset::PixelFormat;

    /// A 1×2 R8 layer: rows `top`, `bottom`.
    fn layer(top: u8, bottom: u8) -> TextureImage {
        TextureImage {
            width: 1,
            height: 2,
            format: PixelFormat::R8,
            bytes: vec![top, bottom],
        }
    }

    /// A `side` × `side` R8 layer whose row `r` holds `base + r`.
    fn square(side: u32, base: u8) -> TextureImage {
        let bytes = (0..side)
            .flat_map(|r| std::iter::repeat_n(base + r as u8, side as usize))
            .collect();
        TextureImage {
            width: side,
            height: side,
            format: PixelFormat::R8,
            bytes,
        }
    }

    #[test]
    fn a_packed_volume_s_size_gives_its_layout() {
        let v = TextureArray::pack_volume(&[square(4, 0), square(4, 10), square(4, 20)]).unwrap();
        assert_eq!((v.layout.gutter, v.layout.mips), (1, 1));
        assert_eq!((v.image.width, v.image.height), (4, 18));
        assert_eq!(ArrayLayout::volume(4, 18), Ok(v.layout));
        // Slice 1: its last row above, its rows, its first row below.
        let row = |r: usize| v.image.bytes[r * 4];
        assert_eq!((row(6), row(7), row(10), row(11)), (13, 10, 13, 10));
        assert!(ArrayLayout::volume(4, 17).is_err());
        assert!(
            TextureArray::pack_volume(&[layer(1, 2)]).is_err(),
            "not square"
        );
    }

    #[test]
    fn layers_stack_with_a_wrapping_gutter_around_each() {
        let a = TextureArray::pack(&[layer(1, 2), layer(3, 4)]).unwrap();
        assert_eq!((a.layout.layers, a.layout.rows), (2, 2));
        assert_eq!((a.layout.gutter, a.layout.mips), (1, 1));
        assert_eq!((a.image.width, a.image.height), (1, 8));
        // Each layer: its last row, its rows, its first row.
        assert_eq!(a.image.bytes, [2, 1, 2, 1, 4, 3, 4, 3]);
        let params = a.params("tiles", "transient:texture/1");
        assert_eq!(params[1].name, "tiles_layout");
    }

    #[test]
    fn mip_chains_keep_whole_layers_and_a_gutter_at_the_last_mip() {
        // 64 rows: gutters of 2^(mips − 1) within an eighth of a layer → 4 mips, gutter 8.
        let a = TextureArray::pack(&[square(64, 0), square(64, 100)]).unwrap();
        assert_eq!((a.layout.mips, a.layout.gutter), (4, 8));
        assert_eq!(a.layout.stride() % (1 << (a.layout.mips - 1)), 0);
        assert_eq!(a.image.height, 2 * (64 + 16));
        let row = |r: usize| a.image.bytes[r * 64];
        // The gutter above layer 1 repeats its last eight rows; below, its first eight.
        assert_eq!(row(80), 100 + 56);
        assert_eq!(row(87), 100 + 63);
        assert_eq!(row(88), 100);
        assert_eq!(row(88 + 64), 100);
        assert_eq!(row(88 + 71), 107);
        // At the last mip the gutter is still a whole row.
        assert_eq!(a.layout.gutter >> (a.layout.mips - 1), 1);
    }

    #[test]
    fn odd_sizes_and_hdr_layers_get_one_mip() {
        assert_eq!(array_mips(31, 31, PixelFormat::Rgba8Srgb), 1);
        assert_eq!(
            array_mips(30, 30, PixelFormat::Rgba8Srgb),
            2,
            "halves once to 15"
        );
        assert_eq!(array_mips(256, 256, PixelFormat::Rgba16Float), 1);
        assert_eq!(
            array_mips(1024, 1024, PixelFormat::Rgba8Srgb),
            MAX_ARRAY_MIPS
        );
    }

    #[test]
    fn mismatched_empty_and_too_many_layers_are_refused() {
        assert!(TextureArray::pack(&[]).is_err());
        let wide = TextureImage {
            width: 2,
            ..layer(0, 0)
        };
        let why = TextureArray::pack(&[layer(0, 0), wide]).unwrap_err();
        assert!(why.contains("layer 1"), "{why}");
        let short = TextureImage {
            bytes: vec![0],
            ..layer(0, 0)
        };
        assert!(TextureArray::pack(&[short]).is_err());
        let many = vec![layer(0, 0); MAX_LAYERS as usize + 1];
        assert!(TextureArray::pack(&many).is_err());
        let tall = vec![square(64, 0); 250];
        let why = ArrayLayout::of(&tall).unwrap_err();
        assert!(why.contains("taller"), "{why}");
    }
}
