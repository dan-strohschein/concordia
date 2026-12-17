//! Backend settings: fuel, NaN canonicalization and the memory cap.

/// A run's fuel budget: `per_run`, plus `per_row` for each batch row and delivered signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fuel {
    /// Fuel every run gets.
    pub per_run: u64,
    /// Extra fuel per batch row and per delivered signal.
    pub per_row: u64,
}

impl Default for Fuel {
    /// 10M per run and 50k per row: enough for typical gameplay runs; a project raises it with
    /// `[scripts] fuel_per_run` / `fuel_per_row` (M21 21.35).
    fn default() -> Self {
        Self {
            per_run: 10_000_000,
            per_row: 50_000,
        }
    }
}

impl Fuel {
    /// A budget with both parts at least 1 (zero would fault every run).
    pub fn new(per_run: u64, per_row: u64) -> Result<Self, String> {
        if per_run == 0 {
            return Err("fuel_per_run must be at least 1".into());
        }
        if per_row == 0 {
            return Err("fuel_per_row must be at least 1".into());
        }
        Ok(Self { per_run, per_row })
    }

    /// The budget for a run over `rows` rows.
    pub fn budget(&self, rows: usize) -> u64 {
        self.per_run
            .saturating_add(self.per_row.saturating_mul(rows as u64))
    }
}

/// The fuel a run over `rows` rows used: its budget less what `store` has left (M21 21.62);
/// `None` when unmetered.
pub(crate) fn used<T>(store: &wasmtime::Store<T>, fuel: Option<Fuel>, rows: usize) -> Option<u64> {
    let budget = fuel?.budget(rows);
    let left = store.get_fuel().ok()?;
    Some(budget.saturating_sub(left))
}

/// Settings for a [`WasmBackend`](crate::WasmBackend).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WasmConfig {
    /// Fuel per run; `None` runs unmetered (benchmarks only).
    pub fuel: Option<Fuel>,
    /// Canonicalize NaNs so float results are bit-identical on every host.
    pub nan_canonicalization: bool,
    /// Largest linear memory an instance may grow to, in bytes.
    pub memory_cap: usize,
    /// Most instances alive at once (the pooling allocator's size; parallel runs need one each).
    pub max_instances: u32,
    /// Most elements in one table (a module's indirect-call table grows with its functions).
    pub max_table_elements: usize,
}

impl Default for WasmConfig {
    fn default() -> Self {
        Self {
            fuel: Some(Fuel::default()),
            nan_canonicalization: true,
            memory_cap: 64 << 20,
            max_instances: 64,
            max_table_elements: 200_000,
        }
    }
}

impl WasmConfig {
    /// The defaults with `fuel` per run.
    pub fn with_fuel(fuel: Fuel) -> Self {
        Self {
            fuel: Some(fuel),
            ..Self::default()
        }
    }

    /// No fuel and no NaN canonicalization: for benchmarks that measure the guards' cost.
    pub fn unguarded() -> Self {
        Self {
            fuel: None,
            nan_canonicalization: false,
            ..Self::default()
        }
    }
}
