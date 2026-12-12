//! Factors over normalized age as `(age, [four channels])` keys, linear between keys and held
//! past the ends, multiplied together at the union of their key times.

/// One factor's keys (empty: 1 everywhere).
pub(super) type Keys = Vec<(f64, [f64; 4])>;

/// A constant factor.
pub(super) fn constant(v: [f64; 4]) -> Keys {
    vec![(0.0, v)]
}

/// Scalar `(age, value)` keys spread into the channels `mask` selects (the others stay 1).
pub(super) fn spread(keys: &[[f64; 2]], mask: [bool; 4]) -> Keys {
    keys.iter()
        .map(|[t, v]| (*t, mask.map(|m| if m { *v } else { 1.0 })))
        .collect()
}

/// `keys` times a constant per channel.
pub(super) fn scaled(keys: Keys, by: [f64; 4]) -> Keys {
    keys.into_iter()
        .map(|(t, v)| (t, std::array::from_fn(|i| v[i] * by[i])))
        .collect()
}

/// The product of `factors` at every time any of them has a key (empty when all are empty).
pub(super) fn product(factors: &[Keys]) -> Keys {
    let mut times: Vec<f64> = factors.iter().flatten().map(|(t, _)| *t).collect();
    times.sort_by(f64::total_cmp);
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    times
        .into_iter()
        .map(|t| {
            let v = factors.iter().fold([1.0; 4], |acc, f| {
                let s = sample(f, t);
                std::array::from_fn(|i| acc[i] * s[i])
            });
            (t, v)
        })
        .collect()
}

/// The factor at `t`: linear between keys, the end values beyond them.
pub(super) fn sample(keys: &[(f64, [f64; 4])], t: f64) -> [f64; 4] {
    let Some(first) = keys.first() else {
        return [1.0; 4];
    };
    if t <= first.0 {
        return first.1;
    }
    for pair in keys.windows(2) {
        let ((a, va), (b, vb)) = (pair[0], pair[1]);
        if t <= b {
            let f = if b > a { (t - a) / (b - a) } else { 1.0 };
            return std::array::from_fn(|i| va[i] + (vb[i] - va[i]) * f);
        }
    }
    keys.last().map_or([1.0; 4], |k| k.1)
}
