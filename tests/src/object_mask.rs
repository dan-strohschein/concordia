//! An object's pixels in a rendered view (M9 9.7d): found from the renderer's
//! `roughness_metallic` view by the object's material, then eroded so that the silhouette, where
//! the path tracer's antialiasing mixes in what lies behind, is left out. Gate tests score an
//! object's reflections with FLIP over these pixels only.

use concordia_testkit::golden::RgbaImage;

/// A set of pixels of a `width` × `height` image, row-major.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    width: u32,
    height: u32,
    set: Vec<bool>,
}

/// How far a `roughness_metallic` texel may be from the material's own values and still be its
/// surface (the gate's materials are at least 0.05 apart in roughness).
const MATCH: f32 = 0.02;

impl Mask {
    /// The pixels of `image` for which `keep` holds of their RGBA bytes.
    pub fn select(image: &RgbaImage, keep: impl Fn([u8; 4]) -> bool) -> Self {
        let set = image
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| keep(*p))
            .collect();
        Self {
            width: image.width(),
            height: image.height(),
            set,
        }
    }

    /// The pixels where a `roughness_metallic` view (roughness in green, metallic in blue,
    /// sRGB-encoded as the output is) shows a surface with `roughness` and `metallic`.
    pub fn of_material(view: &RgbaImage, roughness: f32, metallic: f32) -> Self {
        Self::select(view, |p| {
            (srgb_to_linear(p[1]) - roughness).abs() <= MATCH
                && (srgb_to_linear(p[2]) - metallic).abs() <= MATCH
        })
    }

    /// The pixels whose every neighbour within `by` pixels (a square) is set, so a border `by`
    /// wide is dropped all round (pixels within `by` of the image's edge too).
    pub fn eroded(&self, by: u32) -> Self {
        let (w, h, by) = (self.width as i64, self.height as i64, by as i64);
        let at =
            |x: i64, y: i64| x >= 0 && y >= 0 && x < w && y < h && self.set[(y * w + x) as usize];
        let set = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| (-by..=by).all(|dy| (-by..=by).all(|dx| at(x + dx, y + dy))))
            .collect();
        Self {
            set,
            ..self.clone()
        }
    }

    /// The pixels in either mask (same size).
    pub fn union(&self, other: &Self) -> Self {
        assert_eq!(
            (self.width, self.height),
            (other.width, other.height),
            "masks of one image"
        );
        let set = self
            .set
            .iter()
            .zip(&other.set)
            .map(|(a, b)| *a || *b)
            .collect();
        Self {
            set,
            ..self.clone()
        }
    }

    /// How many pixels are set.
    pub fn count(&self) -> usize {
        self.set.iter().filter(|s| **s).count()
    }

    /// One entry a pixel, row-major (as `flip_score_masked` takes it).
    pub fn pixels(&self) -> &[bool] {
        &self.set
    }

    /// The mask as an image: white where set, black elsewhere (for review pages).
    pub fn image(&self) -> RgbaImage {
        let pixels = self
            .set
            .iter()
            .flat_map(|s| match s {
                true => [255, 255, 255, 255],
                false => [0, 0, 0, 255],
            })
            .collect();
        RgbaImage::new(self.width, self.height, pixels).expect("the mask's own size")
    }
}

/// An sRGB-encoded byte as a linear value in 0–1.
fn srgb_to_linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    match c <= 0.04045 {
        true => c / 12.92,
        false => ((c + 0.055) / 1.055).powf(2.4),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linear_to_srgb(v: f32) -> u8 {
        let c = match v <= 0.003_130_8 {
            true => v * 12.92,
            false => 1.055 * v.powf(1.0 / 2.4) - 0.055,
        };
        (c * 255.0).round() as u8
    }

    /// A `roughness_metallic` view: `inside` (roughness, metallic) in the rectangle `x0..x1`,
    /// `y0..y1`, rough dielectric elsewhere.
    fn view(w: u32, h: u32, rect: [u32; 4], inside: (f32, f32)) -> RgbaImage {
        let [x0, x1, y0, y1] = rect;
        let pixels = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let (r, m) = match (x0..x1).contains(&x) && (y0..y1).contains(&y) {
                    true => inside,
                    false => (0.9, 0.0),
                };
                [0, linear_to_srgb(r), linear_to_srgb(m), 255]
            })
            .collect();
        RgbaImage::new(w, h, pixels).unwrap()
    }

    #[test]
    fn a_material_is_found_by_its_roughness_and_metallic() {
        let v = view(16, 12, [4, 10, 3, 8], (0.02, 1.0));
        let mirror = Mask::of_material(&v, 0.02, 1.0);
        assert_eq!(mirror.count(), 6 * 5);
        assert!(mirror.pixels()[3 * 16 + 4] && !mirror.pixels()[3 * 16 + 3]);
        assert_eq!(Mask::of_material(&v, 0.02, 0.0).count(), 0, "not metal");
        assert_eq!(Mask::of_material(&v, 0.1, 1.0).count(), 0, "rougher");
        let glossy = view(16, 12, [4, 10, 3, 8], (0.15, 0.0));
        assert_eq!(Mask::of_material(&glossy, 0.15, 0.0).count(), 30);
        assert_eq!(
            Mask::of_material(&glossy, 0.1, 0.0).count(),
            0,
            "the coat's"
        );
    }

    #[test]
    fn erosion_drops_the_border_and_the_image_edge() {
        let v = view(16, 12, [4, 10, 3, 8], (0.02, 1.0));
        let m = Mask::of_material(&v, 0.02, 1.0);
        assert_eq!(m.eroded(0), m);
        let e = m.eroded(1);
        assert_eq!(e.count(), 4 * 3);
        assert!(e.pixels()[4 * 16 + 5] && !e.pixels()[3 * 16 + 5]);
        assert_eq!(m.eroded(3).count(), 0);
        let full = Mask::of_material(&view(4, 4, [0, 4, 0, 4], (0.02, 1.0)), 0.02, 1.0);
        assert_eq!(
            full.eroded(1).count(),
            2 * 2,
            "the image's edge is a border"
        );
    }

    #[test]
    fn masks_unite_and_draw() {
        let a = Mask::of_material(&view(8, 8, [0, 2, 0, 2], (0.02, 1.0)), 0.02, 1.0);
        let b = Mask::of_material(&view(8, 8, [4, 8, 4, 8], (0.02, 1.0)), 0.02, 1.0);
        let u = a.union(&b);
        assert_eq!(u.count(), 4 + 16);
        let img = u.image();
        assert_eq!(&img.pixels()[0..4], &[255, 255, 255, 255]);
        assert_eq!(&img.pixels()[8..12], &[0, 0, 0, 255]);
    }
}
