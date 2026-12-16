//! An emitter being built: the interchange emitter plus the factors over life that multiply
//! into its colour ramp and scale curves once every module is read.

use concordia_interchange::{
    IxFlipbook, IxFrames, IxGradientStop, IxMaterialParams, IxParticles, IxSpawnEvent,
};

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
    /// Dynamic material parameters 1 and 2 a module writes, `(age, value)` keys.
    pub params: [Option<Vec<[f64; 2]>>; 2],
    /// The renderer's values for parameters no module writes.
    pub param_defaults: [f64; 2],
    /// The renderer draws with a custom material, which reads the particle's custom data.
    pub custom_material: bool,
    /// Events its particles send into other emitters (`sub_emitter_event`; M21 21.56).
    pub events: Vec<SubEvent>,
}

/// An event an emitter's particles send into another emitter of the system (the addon's
/// `sub_emitter_event`, Niagara's Generate/Receive Event).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SubEvent {
    /// The receiving emitter's `emitter_name`.
    pub target: String,
    /// Which source particles it spawns at.
    pub on: IxSpawnEvent,
    /// Particles per event.
    pub count: u32,
    /// Events per second of a continuous event.
    pub rate: Option<f64>,
    /// The receiver's pool size when set (`max_particles`).
    pub pool: Option<u32>,
    /// The module's report path.
    pub at: String,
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
            params: [None, None],
            param_defaults: [0.0; 2],
            custom_material: false,
            events: Vec::new(),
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
        if self.custom_material || self.params.iter().any(Option::is_some) {
            let [d1, d2] = self.param_defaults;
            let [p1, p2] = self.params;
            // The addon's custom data: rotation, life, then parameters 1 and 2.
            self.p.material_params = Some(IxMaterialParams {
                channels: [
                    vec![[0.0, 0.0]],
                    vec![[0.0, 0.0]],
                    p1.unwrap_or_else(|| vec![[0.0, d1]]),
                    p2.unwrap_or_else(|| vec![[0.0, d2]]),
                ],
                life_channels: true,
            });
        }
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
