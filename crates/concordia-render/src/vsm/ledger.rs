//! The shadow casters' ledger (M4 4.7b): what each caster looked like last frame and whether it
//! is static or dynamic, so a frame can list the spheres whose static pages went stale and the
//! dynamic casters' spheres.

use concordia_assets::Mobility;
use concordia_core::math::{Vec3, Vec4};

/// Frames an `Auto` caster stays dynamic after it last moved.
pub const DYNAMIC_FRAMES: u64 = 60;

/// What a caster looks like to the shadow pages: its world sphere (the one binning and
/// invalidation use) and a hash of its shape (mesh, material, pose).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CasterState {
    /// World centre and radius.
    pub sphere: Vec4,
    /// Hash of what else changes its depth.
    pub shape: u64,
}

/// A caster as the frame sees it: its state, whether it is skinned, and its hint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CasterInput {
    /// Sphere and shape.
    pub state: CasterState,
    /// Skinned casters (and those whose shader graph redraws them every frame, ADR-0386) are
    /// always dynamic.
    pub skinned: bool,
    /// `MeshRenderer.mobility`.
    pub hint: Mobility,
}

/// One frame's verdict.
#[derive(Debug, Clone, PartialEq)]
pub struct LedgerFrame<K> {
    /// Spheres whose static pages are stale, in key order.
    pub stale: Vec<Vec4>,
    /// The dynamic casters, in key order.
    pub dynamic: Vec<K>,
    /// Where each came in the frame's casters, in the same order.
    pub dynamic_at: Vec<u32>,
    /// Their spheres, in the same order.
    pub dynamic_spheres: Vec<Vec4>,
    /// `Static`-hinted casters that moved this frame.
    pub static_hint_moved: Vec<K>,
}

impl<K> Default for LedgerFrame<K> {
    fn default() -> Self {
        Self {
            stale: Vec::new(),
            dynamic: Vec::new(),
            dynamic_at: Vec::new(),
            dynamic_spheres: Vec::new(),
            static_hint_moved: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    state: CasterState,
    dynamic: bool,
    moved_at: Option<u64>,
}

/// Last frame's casters, in key order.
#[derive(Debug, Clone)]
pub struct CasterLedger<K> {
    last: Vec<(K, Entry)>,
    frame: u64,
}

impl<K> Default for CasterLedger<K> {
    fn default() -> Self {
        Self {
            last: Vec::new(),
            frame: 0,
        }
    }
}

/// What a frame makes of one caster.
struct Verdict {
    entry: Entry,
    /// The spheres whose static pages it leaves stale.
    stale: [Option<Vec4>; 2],
    /// It looks different from last frame.
    changed: bool,
}

impl Verdict {
    /// Whether the caster, seen as `input`, moved though it says it never does.
    fn hint_broken(&self, input: &CasterInput) -> bool {
        self.changed && input.hint == Mobility::Static && !input.skinned
    }
}

/// Judges a caster seen as `input` on frame `frame` and as `old` the frame before.
fn judge(old: Option<&Entry>, input: &CasterInput, frame: u64) -> Verdict {
    let changed = old.is_some_and(|o| !same(&o.state, &input.state));
    let moved_at = match changed {
        true => Some(frame),
        false => old.and_then(|o| o.moved_at),
    };
    let dynamic = input.skinned
        || match input.hint {
            Mobility::Movable => true,
            Mobility::Static => false,
            Mobility::Auto => moved_at.is_some_and(|m| frame - m < DYNAMIC_FRAMES),
        };
    let sphere = input.state.sphere;
    let stale = match (old.map(|o| (o.dynamic, o.state.sphere)), dynamic) {
        (None, false) => [Some(sphere), None],
        (Some((false, was)), false) if changed => [Some(was), Some(sphere)],
        (Some((false, was)), true) => [Some(was), None],
        (Some((true, _)), false) => [Some(sphere), None],
        _ => [None, None],
    };
    Verdict {
        entry: Entry {
            state: input.state,
            dynamic,
            moved_at,
        },
        stale,
        changed,
    }
}

impl<K: Copy> LedgerFrame<K> {
    /// Notes `verdict` on caster `key`, the frame's caster `at` seen as `input`; what the ledger
    /// keeps of it.
    fn note(&mut self, key: K, (at, input): (u32, &CasterInput), verdict: Verdict) -> (K, Entry) {
        self.stale.extend(verdict.stale.into_iter().flatten());
        if verdict.entry.dynamic {
            self.dynamic.push(key);
            self.dynamic_at.push(at);
            self.dynamic_spheres.push(input.state.sphere);
        }
        if verdict.hint_broken(input) {
            self.static_hint_moved.push(key);
        }
        (key, verdict.entry)
    }
}

/// The frame's casters in key order, and where each came (`None`: they came in order).
#[allow(clippy::type_complexity)]
fn in_order<K: Ord + Copy + Send + Sync>(
    now: Vec<(K, CasterInput)>,
) -> (Vec<(K, CasterInput)>, Option<Vec<u32>>) {
    if concordia_core::wide::all(now.len().saturating_sub(1), |i| now[i].0 < now[i + 1].0) {
        return (now, None);
    }
    let placed = now.into_iter().zip(0u32..);
    let now = crate::by_key::sorted(placed.map(|((k, input), at)| (k, (input, at))).collect());
    let at = now.iter().map(|(_, (_, at))| *at).collect();
    let now = now.into_iter().map(|(k, (input, _))| (k, input)).collect();
    (now, Some(at))
}

impl<K: Ord + Copy + Send + Sync> CasterLedger<K> {
    /// Records this frame's casters, classifies them and lists what went stale.
    pub fn update(&mut self, now: impl IntoIterator<Item = (K, CasterInput)>) -> LedgerFrame<K> {
        self.frame += 1;
        let frame = self.frame;
        let (now, at) = in_order(now.into_iter().collect());
        let at = |i: usize| at.as_ref().map_or(i as u32, |at| at[i]);
        // The same casters as last frame, usually: each is judged against the one in its place.
        let last = &self.last;
        let same = last.len() == now.len()
            && concordia_core::wide::all(now.len(), |i| last[i].0 == now[i].0);
        if same {
            return self.update_same(&now, at);
        }
        let mut out = LedgerFrame::default();
        let last = std::mem::take(&mut self.last);
        let mut next = Vec::with_capacity(now.len());
        let mut before = last.into_iter().peekable();
        // Both lists are in key order: one walk pairs them. Removed: a static caster leaves its
        // old pages stale.
        let gone = |out: &mut LedgerFrame<K>, old: Entry| {
            out.stale.extend((!old.dynamic).then_some(old.state.sphere));
        };
        for (i, (key, input)) in now.into_iter().enumerate() {
            while let Some((_, old)) = before.next_if(|(k, _)| *k < key) {
                gone(&mut out, old);
            }
            let old = before.next_if(|(k, _)| *k == key).map(|(_, e)| e);
            let verdict = judge(old.as_ref(), &input, frame);
            next.push(out.note(key, (at(i), &input), verdict));
        }
        before.for_each(|(_, old)| gone(&mut out, old));
        self.last = next;
        out
    }

    /// [`CasterLedger::update`] with last frame's casters, each now as `now` says and from where
    /// `at` says: shared among cores.
    fn update_same(
        &mut self,
        now: &[(K, CasterInput)],
        at: impl Fn(usize) -> u32 + Sync + Send,
    ) -> LedgerFrame<K> {
        use concordia_core::wide::filter_map;
        let (last, frame, n) = (&self.last, self.frame, now.len());
        let verdicts =
            concordia_core::wide::collect(n, |i| judge(Some(&last[i].1), &now[i].1, frame));
        let dynamic = filter_map(n, |i| verdicts[i].entry.dynamic.then_some(i));
        let many = dynamic.len();
        let out = LedgerFrame {
            stale: filter_map(2 * n, |i| verdicts[i / 2].stale[i % 2]),
            dynamic: concordia_core::wide::collect(many, |k| now[dynamic[k]].0),
            dynamic_at: concordia_core::wide::collect(many, |k| at(dynamic[k])),
            dynamic_spheres: concordia_core::wide::collect(many, |k| {
                now[dynamic[k]].1.state.sphere
            }),
            static_hint_moved: filter_map(n, |i| {
                verdicts[i].hint_broken(&now[i].1).then(|| now[i].0)
            }),
        };
        concordia_core::wide::update(&mut self.last, |i, (_, entry)| *entry = verdicts[i].entry);
        out
    }

    /// Forgets every caster (the cache was cleared).
    pub fn clear(&mut self) {
        self.last.clear();
    }
}

/// A caster's box for invalidation: its mesh's bounds `aabb` grown to hold each meshlet sphere
/// (centre, radius) in `spheres`, all in object space.
pub fn caster_box(
    aabb: (Vec3, Vec3),
    spheres: impl IntoIterator<Item = (Vec3, f32)>,
) -> (Vec3, Vec3) {
    spheres.into_iter().fold(aabb, |(lo, hi), (c, r)| {
        (lo.min(c - Vec3::splat(r)), hi.max(c + Vec3::splat(r)))
    })
}

/// Whether two states are the same bit for bit.
fn same(a: &CasterState, b: &CasterState) -> bool {
    let bits = |v: Vec4| v.to_array().map(f32::to_bits);
    a.shape == b.shape && bits(a.sphere) == bits(b.sphere)
}
