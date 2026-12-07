//! Native viewport input: mouse gestures over the viewport become editor-camera moves and gizmo
//! drags in Rust, so they never wait on the page. Godot-style, like the web UI: middle-drag
//! orbits, Shift+middle-drag pans, Alt+left-drag emulates the middle button, the wheel zooms, and
//! left-dragging a gizmo handle moves the entity. Other left clicks (selection) stay with the
//! page. Positions are viewport pixels, y down.

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Other,
}

/// A mouse event, in viewport pixels (y down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    Down {
        button: Button,
        x: f64,
        y: f64,
        alt: bool,
        shift: bool,
    },
    Drag {
        x: f64,
        y: f64,
    },
    Up,
    /// Scroll with the content-moves deltas (`scrollingDeltaX/Y`, y up): pixels when `precise` (a
    /// trackpad), else lines (a wheel's notches).
    Scroll {
        dx: f64,
        dy: f64,
        precise: bool,
    },
    /// A trackpad pinch: the change in scale (`magnification`), positive when the fingers spread.
    Magnify {
        by: f64,
    },
}

/// What a two-finger trackpad swipe does (ADR-0383; the author's default is pan).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Swipe {
    #[default]
    Pan,
    Zoom,
    Orbit,
}

/// Pixels of precise scrolling that make one zoom step at sensitivity 1 (ADR-0383).
pub const PIXELS_PER_ZOOM_STEP: f64 = 100.0;

/// The user's navigation settings (ADR-0383): sensitivities within 0.1–5, and invert zoom.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(try_from = "RawNavSettings")]
pub struct NavSettings {
    zoom: f32,
    orbit: f32,
    pan: f32,
    invert_zoom: bool,
    swipe: Swipe,
}

impl Default for NavSettings {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            orbit: 1.0,
            pan: 1.0,
            invert_zoom: false,
            swipe: Swipe::Pan,
        }
    }
}

impl NavSettings {
    /// The lowest and highest sensitivity.
    pub const RANGE: std::ops::RangeInclusive<f32> = 0.1..=5.0;

    /// Settings with each sensitivity checked against [`Self::RANGE`].
    pub fn new(zoom: f32, orbit: f32, pan: f32, invert_zoom: bool) -> Result<Self, String> {
        let check = |name: &str, v: f32| match Self::RANGE.contains(&v) {
            true => Ok(v),
            false => Err(format!("{name} sensitivity must be within 0.1–5, got {v}")),
        };
        Ok(Self {
            zoom: check("zoom", zoom)?,
            orbit: check("orbit", orbit)?,
            pan: check("pan", pan)?,
            invert_zoom,
            swipe: Swipe::Pan,
        })
    }

    /// These settings with a trackpad swipe doing `swipe`.
    pub fn with_swipe(self, swipe: Swipe) -> Self {
        Self { swipe, ..self }
    }

    /// The move for a trackpad swipe of (dx, dy) pixels, or `None` for no movement.
    fn swipe_move(&self, dx: f64, dy: f64) -> Option<Nav> {
        if !(dx.is_finite() && dy.is_finite()) || (dx == 0.0 && dy == 0.0) {
            return None;
        }
        let scaled = |k: f32| Some([dx as f32 * k, dy as f32 * k]);
        Some(match self.swipe {
            Swipe::Pan => Nav {
                pan: scaled(self.pan),
                ..Nav::default()
            },
            Swipe::Orbit => Nav {
                orbit: scaled(self.orbit),
                ..Nav::default()
            },
            Swipe::Zoom => Nav {
                zoom: Some(self.zoom_steps(dy, true)?),
                ..Nav::default()
            },
        })
    }

    /// Zoom steps for a pinch that scaled by `1 + by`: the scene follows the fingers, so spreading
    /// them by 10% is one step in (a step is 10%). Invert zoom doesn't apply to a pinch.
    fn pinch_steps(&self, by: f64) -> Option<f32> {
        let scale = 1.0 + by;
        if by == 0.0 || !by.is_finite() || scale <= 0.0 {
            return None;
        }
        Some((-scale.ln() / 1.1f64.ln()) as f32 * self.zoom)
    }

    /// Zoom steps for a scroll (positive zooms out), or `None` for no movement.
    fn zoom_steps(&self, dy: f64, precise: bool) -> Option<f32> {
        if dy == 0.0 || !dy.is_finite() {
            return None;
        }
        let steps = if precise {
            dy / PIXELS_PER_ZOOM_STEP
        } else {
            dy
        };
        // Content moving up (dy > 0) is a wheel turn away: zoom in.
        let sign = if self.invert_zoom { 1.0 } else { -1.0 };
        Some(sign * steps as f32 * self.zoom)
    }
}

/// The settings as the page sends them (camelCase), checked by [`NavSettings::new`].
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawNavSettings {
    zoom_sensitivity: f32,
    orbit_sensitivity: f32,
    pan_sensitivity: f32,
    invert_zoom: bool,
    trackpad_swipe: Swipe,
}

impl TryFrom<RawNavSettings> for NavSettings {
    type Error = String;
    fn try_from(r: RawNavSettings) -> Result<Self, String> {
        Self::new(
            r.zoom_sensitivity,
            r.orbit_sensitivity,
            r.pan_sensitivity,
            r.invert_zoom,
        )
        .map(|s| s.with_swipe(r.trackpad_swipe))
    }
}

/// A camera move, in screen pixels with y down (as `viewport.navigate` takes it).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Nav {
    pub orbit: Option<[f32; 2]>,
    pub pan: Option<[f32; 2]>,
    pub zoom: Option<f32>,
}

impl Nav {
    /// Both moves as one.
    pub fn merge(self, other: Nav) -> Nav {
        let pair = |a: Option<[f32; 2]>, b: Option<[f32; 2]>| match (a, b) {
            (Some(a), Some(b)) => Some([a[0] + b[0], a[1] + b[1]]),
            (a, b) => a.or(b),
        };
        Nav {
            orbit: pair(self.orbit, other.orbit),
            pan: pair(self.pan, other.pan),
            zoom: match (self.zoom, other.zoom) {
                (Some(a), Some(b)) => Some(a + b),
                (a, b) => a.or(b),
            },
        }
    }

    /// Whether it moves the camera at all.
    pub fn is_move(&self) -> bool {
        self.orbit.is_some() || self.pan.is_some() || self.zoom.is_some()
    }
}

/// A step of a native gizmo drag (`viewport.gizmo`).
#[derive(Debug, Clone, PartialEq)]
pub enum GizmoStep {
    Begin {
        entity: String,
        axis: String,
        x: f64,
        y: f64,
    },
    Move {
        x: f64,
        y: f64,
    },
    End,
}

/// What a consumed event does.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Nav(Nav),
    Gizmo(GizmoStep),
}

#[derive(Debug, Clone, Copy)]
enum Mode {
    Orbit,
    Pan,
    Gizmo,
}

#[derive(Debug, Clone, Copy)]
struct Drag {
    x: f64,
    y: f64,
    mode: Mode,
}

/// Finds the gizmo handle under a press: (entity, axis), or `None`.
pub type HitTest = Box<dyn Fn(f64, f64) -> Option<(String, String)>>;

/// Tracks one drag at a time; asks the engine (through the hit-test) whether a press grabs the
/// gizmo.
#[derive(Default)]
pub struct Navigator {
    drag: Option<Drag>,
    settings: NavSettings,
    hit: Option<HitTest>,
    /// Another workspace tab shows (ADR-0381): every event goes to the page.
    hidden: bool,
}

impl std::fmt::Debug for Navigator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Navigator")
            .field("drag", &self.drag)
            .field("hidden", &self.hidden)
            .finish_non_exhaustive()
    }
}

impl Navigator {
    /// How to find the gizmo handle under a press (the engine's hit-test).
    pub fn set_hit_test(&mut self, hit: HitTest) {
        self.hit = Some(hit);
    }

    /// The user's navigation settings (ADR-0383).
    pub fn set_settings(&mut self, settings: NavSettings) {
        self.settings = settings;
    }

    /// Shows or hides the viewport; hiding drops any drag in progress.
    pub fn set_visible(&mut self, visible: bool) {
        self.hidden = !visible;
        if self.hidden {
            self.drag = None;
        }
    }

    /// Handles an event; `in_slot` says whether it is over the viewport. Returns what it does when
    /// the viewport consumes it, `None` when the page should get it.
    pub fn handle(&mut self, input: Input, in_slot: bool) -> Option<Action> {
        if self.hidden {
            return None;
        }
        match input {
            Input::Down {
                button,
                x,
                y,
                alt,
                shift,
            } => self.press(button, x, y, alt, shift, in_slot),
            Input::Drag { x, y } => {
                let drag = self.drag.as_mut()?;
                let delta = [(x - drag.x) as f32, (y - drag.y) as f32];
                (drag.x, drag.y) = (x, y);
                let scaled = |k: f32| Some([delta[0] * k, delta[1] * k]);
                Some(match drag.mode {
                    Mode::Orbit => Action::Nav(Nav {
                        orbit: scaled(self.settings.orbit),
                        ..Nav::default()
                    }),
                    Mode::Pan => Action::Nav(Nav {
                        pan: scaled(self.settings.pan),
                        ..Nav::default()
                    }),
                    Mode::Gizmo => Action::Gizmo(GizmoStep::Move { x, y }),
                })
            }
            Input::Up => self.drag.take().map(|d| match d.mode {
                Mode::Gizmo => Action::Gizmo(GizmoStep::End),
                _ => Action::Nav(Nav::default()),
            }),
            // A wheel always zooms; a trackpad swipe does what the settings say.
            Input::Scroll { dx, dy, precise } if in_slot => match precise {
                true => self.settings.swipe_move(dx, dy).map(Action::Nav),
                false => Some(Action::Nav(Nav {
                    zoom: Some(self.settings.zoom_steps(dy, false)?),
                    ..Nav::default()
                })),
            },
            Input::Magnify { by } if in_slot => Some(Action::Nav(Nav {
                zoom: Some(self.settings.pinch_steps(by)?),
                ..Nav::default()
            })),
            Input::Scroll { .. } | Input::Magnify { .. } => None,
        }
    }

    fn press(
        &mut self,
        button: Button,
        x: f64,
        y: f64,
        alt: bool,
        shift: bool,
        in_slot: bool,
    ) -> Option<Action> {
        if !in_slot {
            return None;
        }
        if button == Button::Middle || (button == Button::Left && alt) {
            let mode = if shift { Mode::Pan } else { Mode::Orbit };
            self.drag = Some(Drag { x, y, mode });
            return Some(Action::Nav(Nav::default()));
        }
        if button != Button::Left {
            return None;
        }
        let (entity, axis) = (self.hit.as_ref()?)(x, y)?;
        self.drag = Some(Drag {
            x,
            y,
            mode: Mode::Gizmo,
        });
        Some(Action::Gizmo(GizmoStep::Begin { entity, axis, x, y }))
    }
}

/// Passes the latest value at most once per `interval`; a held value waits for [`Throttle::flush`].
/// The page draws at 60 Hz, so sending it every native camera move only busies the main thread.
#[derive(Debug)]
pub struct Throttle<T> {
    interval: std::time::Duration,
    last: Option<std::time::Instant>,
    pending: Option<T>,
}

impl<T> Throttle<T> {
    pub fn new(interval: std::time::Duration) -> Self {
        Self {
            interval,
            last: None,
            pending: None,
        }
    }

    /// `value` to send now, or `None` while it is held (replacing any older held value).
    pub fn offer(&mut self, value: T, now: std::time::Instant) -> Option<T> {
        if self
            .last
            .is_some_and(|t| now.duration_since(t) < self.interval)
        {
            self.pending = Some(value);
            return None;
        }
        self.last = Some(now);
        self.pending = None;
        Some(value)
    }

    /// Whether a value is held.
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// The held value, if any.
    pub fn flush(&mut self) -> Option<T> {
        self.pending.take()
    }
}
