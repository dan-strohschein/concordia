//! An emitter being built: the interchange emitter plus the factors over life that multiply
//! into its colour ramp and scale curves once every module is read.

use concordia_interchange::{IxFlipbook, IxFrames, IxGradientStop, IxParticles};

use super::keys::{self, Keys};

/// Most particles alive at once an emitter may ask for.
const MOST: f64 = 4_194_304.0;

/// An emitter being read.
pub(super) struct Draft {
    /// The emitter so far.
    pub p: IxParticles,
    /// Colour factors over life (RGBA), multiplied together.
    pub colors: Vec<Keys>,
    /// Scale factors over life (x, y, z), multiplied together.
    pub sizes: Vec<Keys>,
    /// A module replaces the spawn colour rather than multiplying it.
    pub replace_color: bool,
    /// How flipbook cells advance (none: they don't).
    pub frames: Option<IxFrames>,
    /// The renderer's flipbook grid: columns, rows.
    pub grid: [u32; 2],
}

impl Draft {
    /// An emitter named `name` with the addon's defaults: one-second particles at the
    /// origin, 0.1 wide, white, still.
    pub fn new(name: String) -> Self {
        let p = IxParticles {
            name,
            scale: [0.1; 2],
            scale_axes: Some([[1.0; 3]; 2]),
            ..IxParticles::default()
        };
        Self {
            p,
            colors: Vec::new(),
            sizes: Vec::new(),
            replace_color: false,
            frames: None,
            grid: [1, 1],
        }
    }

    /// Room for `alive` particles at once (at least one).
    pub fn capacity(&mut self, alive: f64) {
        self.p.amount = alive.ceil().clamp(1.0, MOST) as u32;
    }

    /// The finished emitter: factors multiplied into the colour ramp and per-axis scale curve,
    /// the flipbook from the grid and the cell rule.
    pub fn finish(mut self) -> IxParticles {
        if self.replace_color {
            self.p.color = [1.0; 4];
            self.p.color_alt = None;
        }
        self.p.color_ramp = keys::product(&self.colors)
            .into_iter()
            .map(|(offset, color)| IxGradientStop {
                offset: offset.clamp(0.0, 1.0),
                color,
            })
            .collect();
        self.p.scale_curve_axes = keys::product(&self.sizes)
            .into_iter()
            .map(|(t, [x, y, z, _])| [t, x, y, z])
            .collect();
        let [columns, rows] = self.grid;
        if columns * rows > 1 {
            self.p.flipbook = Some(IxFlipbook {
                columns,
                rows,
                frames: self.frames.unwrap_or(IxFrames::First),
            });
        }
        self.p
    }
}
