//! Each event's instruction order (12.2): its listed units in order, each preceded by the pure
//! units it needs that haven't run yet, dependencies first and ties by name.

/// The order to run one event in. `list` holds the event's units; `deps[u]` the units `u`'s
/// inputs read, sorted by name; `pure[u]` whether `u` is pulled rather than listed.
pub(crate) fn schedule(list: &[usize], deps: &[Vec<usize>], pure: &[bool]) -> Vec<usize> {
    let mut order = Order {
        deps,
        pure,
        pulled: vec![false; deps.len()],
        out: Vec::new(),
    };
    for &u in list {
        order.pull_deps(u);
        order.out.push(u);
    }
    order.out
}

struct Order<'a> {
    deps: &'a [Vec<usize>],
    pure: &'a [bool],
    pulled: Vec<bool>,
    out: Vec<usize>,
}

impl Order<'_> {
    /// Emits `u`'s pure dependencies that haven't run, each after its own.
    fn pull_deps(&mut self, u: usize) {
        for &d in &self.deps[u] {
            if self.pure[d] && !self.pulled[d] {
                self.pulled[d] = true;
                self.pull_deps(d);
                self.out.push(d);
            }
        }
    }
}
