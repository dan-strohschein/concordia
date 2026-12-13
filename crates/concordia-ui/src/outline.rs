//! Glyph outlines (M21 21.40, ADR-0455): a coverage mask dilated by a radius, the second raster an
//! outlined glyph draws beneath its fill (Unreal's font `OutlineSettings`, Godot's
//! `outline_size`). Pure and deterministic: an antialiased disc max filter over the coverage.

/// The largest outline radius, in pixels.
pub const MAX_OUTLINE: f32 = 64.0;

/// A dilated mask: its coverage, size and how far it grew on each side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dilated {
    /// Coverage, rows top to bottom.
    pub pixels: Vec<u8>,
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
    /// Pixels added on every side.
    pub grow: u32,
}

/// `mask` (`w` × `h` coverage) dilated by `radius` pixels: each pixel takes the largest
/// coverage within the radius, fading over one more pixel so the edge stays antialiased.
pub fn dilate(mask: &[u8], w: u32, h: u32, radius: f32) -> Dilated {
    debug_assert_eq!(mask.len(), (w * h) as usize);
    let radius = radius.clamp(0.0, MAX_OUTLINE);
    let grow = radius.ceil() as u32;
    let (ow, oh) = (w + 2 * grow, h + 2 * grow);
    let reach = grow as i32;
    let kernel = kernel(radius, reach);
    let mut pixels = vec![0u8; (ow * oh) as usize];
    for oy in 0..oh as i32 {
        for ox in 0..ow as i32 {
            let mut best = 0u32;
            for (dy, dx, weight) in &kernel {
                let (sx, sy) = (ox - reach + dx, oy - reach + dy);
                if sx < 0 || sy < 0 || sx >= w as i32 || sy >= h as i32 {
                    continue;
                }
                let c = u32::from(mask[(sy as u32 * w + sx as u32) as usize]);
                best = best.max(c * weight / 255);
                if best == 255 {
                    break;
                }
            }
            pixels[(oy as u32 * ow + ox as u32) as usize] = best as u8;
        }
    }
    Dilated {
        pixels,
        w: ow,
        h: oh,
        grow,
    }
}

/// The disc's offsets with weights 0..=255: full within `radius`, fading to zero one pixel out.
fn kernel(radius: f32, reach: i32) -> Vec<(i32, i32, u32)> {
    let mut out = Vec::new();
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let d = ((dx * dx + dy * dy) as f32).sqrt();
            let weight = (radius + 1.0 - d).clamp(0.0, 1.0);
            if weight > 0.0 {
                out.push((dy, dx, (weight * 255.0).round() as u32));
            }
        }
    }
    out.sort_by_key(|(_, _, w)| std::cmp::Reverse(*w));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dot_grows_into_a_disc() {
        let d = dilate(&[255], 1, 1, 2.0);
        assert_eq!((d.w, d.h, d.grow), (5, 5, 2));
        assert_eq!(d.pixels[2 * 5 + 2], 255);
        assert_eq!(d.pixels[2 * 5], 255, "two pixels left is inside the radius");
        assert!(d.pixels[0] < 255, "the corner is outside the disc");
    }

    #[test]
    fn zero_radius_keeps_the_mask() {
        let mask = [0, 128, 255, 7];
        assert_eq!(dilate(&mask, 2, 2, 0.0).pixels, mask);
    }
}
