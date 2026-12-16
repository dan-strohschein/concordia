//! Mouse-wheel and trackpad scrolling, in lines, and trackpad pinches (M21 21.60).

use concordia_input::InputEvent;
use winit::event::MouseScrollDelta;

/// Logical pixels one scroll line stands for when a trackpad reports pixels.
pub const SCROLL_LINE_PX: f32 = 20.0;

/// The engine's `Scroll` event (in lines) for a winit scroll delta at a window scale factor.
pub fn scroll_from_winit(delta: MouseScrollDelta, scale: f64) -> InputEvent {
    match delta {
        MouseScrollDelta::LineDelta(dx, dy) => InputEvent::Scroll { dx, dy },
        MouseScrollDelta::PixelDelta(p) => {
            let logical = p.to_logical::<f32>(scale);
            InputEvent::Scroll {
                dx: logical.x / SCROLL_LINE_PX,
                dy: logical.y / SCROLL_LINE_PX,
            }
        }
    }
}

/// The engine's `Magnify` event for a winit pinch delta (M21 21.60): winit's delta is the
/// magnification change (positive zooms in), Godot's factor is the scale, so 1 + delta; a
/// delta that would make the factor non-positive is clamped just above 0.
pub fn magnify_from_winit(delta: f64) -> Option<InputEvent> {
    delta.is_finite().then(|| InputEvent::Magnify {
        factor: ((1.0 + delta) as f32).max(MIN_MAGNIFY),
    })
}

/// The smallest pinch factor sent (a pinch can't scale to zero).
const MIN_MAGNIFY: f32 = 1e-3;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pinch_delta_becomes_a_factor() {
        assert_eq!(
            magnify_from_winit(0.25),
            Some(InputEvent::Magnify { factor: 1.25 })
        );
        assert_eq!(
            magnify_from_winit(-0.5),
            Some(InputEvent::Magnify { factor: 0.5 })
        );
        assert_eq!(
            magnify_from_winit(-2.0),
            Some(InputEvent::Magnify {
                factor: MIN_MAGNIFY
            })
        );
        assert_eq!(magnify_from_winit(f64::NAN), None);
    }
}
