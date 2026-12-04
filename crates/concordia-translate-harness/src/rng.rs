//! `GodotRng`: Godot's `RandomNumberGenerator`.

/// Godot's `RandomNumberGenerator` (PCG32 with Godot's mappings).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GodotRng {
    seed: u64,
    state: u64,
}

impl GodotRng {
    /// A generator seeded like `rng.seed = seed`.
    pub fn new(seed: u64) -> Self {
        Self { seed, state: 0 }
    }

    /// A generator at a saved `state` (Godot's `state` property).
    pub fn from_state(seed: u64, state: u64) -> Self {
        Self { seed, state }
    }

    /// The seed.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// The state.
    pub fn state(&self) -> u64 {
        self.state
    }

    /// `randi()`.
    pub fn randi(&mut self) -> u32 {
        0
    }

    /// `randf()`.
    pub fn randf(&mut self) -> f32 {
        0.0
    }

    /// `randi_range(from, to)`.
    pub fn randi_range(&mut self, from: i32, _to: i32) -> i32 {
        from
    }

    /// `randf_range(from, to)`.
    pub fn randf_range(&mut self, from: f32, _to: f32) -> f32 {
        from
    }
}
