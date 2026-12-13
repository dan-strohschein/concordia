//! Texture arrays (M21 21.40, ADR-0455; Unreal's `UTexture2DArray`, Godot's
//! `Texture2DArray.create_from_images`): layers of one size and format, packed into one 2D
//! texture so materials sample them through the ordinary bindless table. Layers stack top to
//! bottom, each between a one-row gutter above (its last row) and below (its first row), so
//! bilinear filtering wraps vertically inside a layer exactly. A material reads layer `l` with
//! `sample_layer(cx.d, p.<name>, p.<name>_layout, uv, l)`; `<name>_layout` holds
//! (layers, rows per layer).

use super::{Param, TextureImage};

/// The most layers an array holds.
pub const MAX_LAYERS: u32 = 256;

/// A packed texture array: the 2D image to make and its layout.
#[derive(Debug, Clone, PartialEq)]
pub struct TextureArray {
    /// The packed image (`layers × (rows + 2)` rows).
    pub image: TextureImage,
    /// How many layers.
    pub layers: u32,
    /// Rows per layer (the layers' height).
    pub rows: u32,
}

impl TextureArray {
    /// Packs `layers`, which must share one size and format (1 to [`MAX_LAYERS`]).
    pub fn pack(layers: &[TextureImage]) -> Result<Self, String> {
        let first = layers
            .first()
            .ok_or("a texture array needs at least one layer")?;
        let count = u32::try_from(layers.len())
            .ok()
            .filter(|n| *n <= MAX_LAYERS)
            .ok_or_else(|| format!("{} layers; at most {MAX_LAYERS}", layers.len()))?;
        let row = first.width as usize * first.format.bytes_per_pixel();
        let height = first.height as usize;
        if row == 0 || height == 0 {
            return Err("layers must not be empty".to_owned());
        }
        let mut bytes = Vec::with_capacity(layers.len() * (height + 2) * row);
        for (i, layer) in layers.iter().enumerate() {
            check_layer(i, layer, first, row * height)?;
            let rows = |r: usize| &layer.bytes[r * row..(r + 1) * row];
            bytes.extend_from_slice(rows(height - 1));
            bytes.extend_from_slice(&layer.bytes);
            bytes.extend_from_slice(rows(0));
        }
        let packed_height = u32::try_from(layers.len() * (height + 2))
            .map_err(|_| "the packed array is too tall".to_owned())?;
        Ok(Self {
            image: TextureImage {
                width: first.width,
                height: packed_height,
                format: first.format,
                bytes,
            },
            layers: count,
            rows: first.height,
        })
    }

    /// The parameters that bind texture `reference` (this array, made) to a material's array
    /// parameter `name`: the texture and `<name>_layout`.
    pub fn params(&self, name: &str, reference: &str) -> Vec<Param> {
        vec![
            Param::texture(name, reference),
            Param::vector(layout_name(name), &[self.layers as f32, self.rows as f32]),
        ]
    }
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

    #[test]
    fn layers_stack_with_a_wrapping_gutter_around_each() {
        let a = TextureArray::pack(&[layer(1, 2), layer(3, 4)]).unwrap();
        assert_eq!((a.layers, a.rows), (2, 2));
        assert_eq!((a.image.width, a.image.height), (1, 8));
        // Each layer: its last row, its rows, its first row.
        assert_eq!(a.image.bytes, [2, 1, 2, 1, 4, 3, 4, 3]);
        let params = a.params("tiles", "transient:texture/1");
        assert_eq!(params[1].name, "tiles_layout");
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
    }
}
