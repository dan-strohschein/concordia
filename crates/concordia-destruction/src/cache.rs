//! Destruction caches (M8 8.6, ADR-0181): every part of one breakable's collapse, per tick,
//! quantized and thinned to what interpolation can't recover, with keyframes of velocity and
//! fragment state for switching to live simulation.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3, portable};
use concordia_scene::builtin::{Transform, Velocity};
use serde::{Deserialize, Serialize};

use crate::{DestructionError, Fragment};

/// Bumped when the encoding changes.
pub const CACHE_VERSION: u32 = 1;

/// How finely a cache records.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CacheSpec {
    /// Position step in metres; playback stays within it.
    pub step: f32,
    /// Rotation tolerance in radians; playback stays within it.
    pub angle: f32,
    /// Ticks between keyframes (replay format 2's checkpoint interval).
    pub checkpoint_every: u32,
}

impl Default for CacheSpec {
    /// 1 mm, 0.1° and keyframes every 60 ticks.
    fn default() -> Self {
        Self {
            step: 0.001,
            angle: 0.1_f32.to_radians(),
            checkpoint_every: 60,
        }
    }
}

/// The angle in radians between two unit rotations, exact for small turns (unlike glam's
/// `angle_between`, whose 2·acos of the dot is ~10⁻⁴ rad coarse near the cache's 0.1°).
pub fn turn_between(a: Quat, b: Quat) -> f32 {
    let r = a.conjugate() * b;
    2.0 * portable::atan2f(r.xyz().length(), r.w.abs())
}

/// One part of the breakable on one tick, as recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct PartState {
    /// Its entity (deterministic: derived from its parent and lowest piece).
    pub id: EntityId,
    /// Where it is.
    pub transform: Transform,
    /// How it moves.
    pub velocity: Velocity,
    /// Its fragment state.
    pub fragment: Fragment,
}

/// A part's state at a keyframe, for switching to live simulation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    /// The cache tick.
    pub tick: u32,
    /// Its velocity then.
    pub velocity: Velocity,
    /// Its fragment then.
    pub fragment: Fragment,
}

/// A part as played back on one tick.
#[derive(Debug, Clone, PartialEq)]
pub struct Posed<'a> {
    /// Its entity.
    pub id: EntityId,
    /// Its pieces.
    pub pieces: &'a [u32],
    /// Where it is.
    pub transform: Transform,
}

/// One stored sample: a quantized position and a smallest-three rotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Sample {
    tick: u32,
    at: [i32; 3],
    turn: [i16; 3],
    largest: u8,
}

/// One part's life in the cache.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Track {
    id: EntityId,
    pieces: Vec<u32>,
    from: u32,
    to: u32,
    scale: Vec3,
    samples: Vec<Sample>,
    keys: Vec<Keyframe>,
}

/// A recorded collapse.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cache {
    /// The encoding's version ([`CACHE_VERSION`]).
    pub version: u32,
    /// The tick rate it was recorded at.
    pub rate_hz: u32,
    /// Ticks recorded.
    pub ticks: u32,
    /// The position step in metres.
    pub step: f32,
    /// Ticks between keyframes.
    pub checkpoint_every: u32,
    tracks: Vec<Track>,
}

/// Builds a cache tick by tick.
#[derive(Debug, Clone)]
pub struct Recorder {
    spec: CacheSpec,
    rate_hz: u32,
    tick: u32,
    open: BTreeMap<EntityId, Raw>,
    done: Vec<Raw>,
}

/// A part's unthinned life while recording.
#[derive(Debug, Clone)]
struct Raw {
    id: EntityId,
    pieces: Vec<u32>,
    from: u32,
    scale: Vec3,
    poses: Vec<(Vec3, Quat)>,
    keys: Vec<Keyframe>,
}

impl Recorder {
    /// A recorder at `rate_hz`; the spec's step and angle must be positive and its interval at
    /// least 1.
    pub fn new(spec: CacheSpec, rate_hz: u32) -> Result<Self, DestructionError> {
        let positive = |v: f32| v.is_finite() && v > 0.0;
        if !positive(spec.step) || !positive(spec.angle) {
            return Err(bad("the step and angle must be positive"));
        }
        if spec.checkpoint_every == 0 || rate_hz == 0 {
            return Err(bad(
                "the keyframe interval and tick rate must be at least 1",
            ));
        }
        Ok(Self {
            spec,
            rate_hz,
            tick: 0,
            open: BTreeMap::new(),
            done: Vec::new(),
        })
    }

    /// Records one tick: every part alive after it.
    pub fn push(&mut self, parts: Vec<PartState>) {
        let tick = self.tick;
        let key = tick.is_multiple_of(self.spec.checkpoint_every);
        let mut alive = BTreeMap::new();
        for p in parts {
            let mut raw = self.open.remove(&p.id).unwrap_or_else(|| Raw {
                id: p.id,
                pieces: p.fragment.pieces.clone(),
                from: tick,
                scale: p.transform.scale,
                poses: Vec::new(),
                keys: Vec::new(),
            });
            if key || raw.poses.is_empty() {
                raw.keys.push(Keyframe {
                    tick,
                    velocity: p.velocity,
                    fragment: p.fragment,
                });
            }
            raw.poses
                .push((p.transform.translation, p.transform.rotation.normalize()));
            alive.insert(p.id, raw);
        }
        self.done
            .extend(std::mem::replace(&mut self.open, alive).into_values());
        self.tick += 1;
    }

    /// Ticks pushed so far.
    pub fn ticks(&self) -> u32 {
        self.tick
    }

    /// The cache of every tick pushed.
    pub fn finish(mut self) -> Cache {
        self.done
            .extend(std::mem::take(&mut self.open).into_values());
        let mut tracks: Vec<Track> = self.done.iter().map(|r| thin(r, &self.spec)).collect();
        tracks.sort_by_key(|t| (t.id, t.from));
        Cache {
            version: CACHE_VERSION,
            rate_hz: self.rate_hz,
            ticks: self.tick,
            step: self.spec.step,
            checkpoint_every: self.spec.checkpoint_every,
            tracks,
        }
    }
}

/// `raw` as a track: the samples linear interpolation can't recover within the spec, plus its
/// ends and keyframes.
fn thin(raw: &Raw, spec: &CacheSpec) -> Track {
    let n = raw.poses.len();
    let samples: Vec<Sample> = (0..n)
        .map(|i| sample(raw.from + i as u32, raw.poses[i], spec.step))
        .collect();
    let forced =
        |i: usize| i + 1 == n || (raw.from + i as u32).is_multiple_of(spec.checkpoint_every);
    let fits = |a: usize, b: usize| {
        (a + 1..b).all(|i| {
            let (at, turn) = between(&samples[a], &samples[b], raw.from + i as u32, spec.step);
            let (want_at, want_turn) = raw.poses[i];
            at.distance(want_at) <= spec.step && turn_between(turn, want_turn) <= spec.angle
        })
    };
    let mut kept = vec![samples[0]];
    let (mut a, mut j) = (0, 1);
    while j < n {
        if !fits(a, j) {
            a = j - 1;
            kept.push(samples[a]);
            continue;
        }
        if forced(j) {
            kept.push(samples[j]);
            a = j;
        }
        j += 1;
    }
    Track {
        id: raw.id,
        pieces: raw.pieces.clone(),
        from: raw.from,
        to: raw.from + n as u32 - 1,
        scale: raw.scale,
        samples: kept,
        keys: raw.keys.clone(),
    }
}

impl Cache {
    /// Every part alive at `tick`, in id order.
    pub fn at(&self, tick: u32) -> Vec<Posed<'_>> {
        self.tracks
            .iter()
            .filter(|t| (t.from..=t.to).contains(&tick))
            .map(|t| Posed {
                id: t.id,
                pieces: &t.pieces,
                transform: t.pose(tick, self.step),
            })
            .collect()
    }

    /// `id`'s latest keyframe at or before `tick`, while it is alive then.
    pub fn keyframe(&self, id: EntityId, tick: u32) -> Option<&Keyframe> {
        let track = self
            .tracks
            .iter()
            .find(|t| t.id == id && (t.from..=t.to).contains(&tick))?;
        let n = track.keys.partition_point(|k| k.tick <= tick);
        track.keys.get(n.checked_sub(1)?)
    }

    /// Parts held over the cache's whole length.
    pub fn parts(&self) -> u32 {
        self.tracks.len() as u32
    }

    /// Samples stored, over every part.
    pub fn samples(&self) -> usize {
        self.tracks.iter().map(|t| t.samples.len()).sum()
    }

    /// The cache's bytes.
    pub fn encode(&self) -> Result<Vec<u8>, DestructionError> {
        concordia_assets::encode(self).map_err(|e| bad(e.to_string()))
    }

    /// A cache from its bytes; another version is an error.
    pub fn decode(bytes: &[u8]) -> Result<Self, DestructionError> {
        let version: u32 = concordia_assets::decode(bytes).map_err(|e| bad(e.to_string()))?;
        if version != CACHE_VERSION {
            return Err(bad(format!(
                "version {version}, but this engine reads version {CACHE_VERSION}: record it again"
            )));
        }
        concordia_assets::decode(bytes).map_err(|e| bad(e.to_string()))
    }
}

impl Track {
    /// Its transform at `tick` (within its life), interpolated between stored samples.
    fn pose(&self, tick: u32, step: f32) -> Transform {
        let n = self.samples.partition_point(|s| s.tick <= tick);
        let a = &self.samples[n.saturating_sub(1)];
        let b = self.samples.get(n).unwrap_or(a);
        let (translation, rotation) = between(a, b, tick, step);
        Transform {
            translation,
            rotation,
            scale: self.scale,
        }
    }
}

/// The pose at `tick` between samples `a` and `b`: linear in position, spherical in rotation.
fn between(a: &Sample, b: &Sample, tick: u32, step: f32) -> (Vec3, Quat) {
    let (pa, ra) = unpack(a, step);
    if b.tick <= a.tick {
        return (pa, ra);
    }
    let (pb, rb) = unpack(b, step);
    let t = (tick - a.tick) as f32 / (b.tick - a.tick) as f32;
    (pa.lerp(pb, t), ra.slerp(rb, t))
}

/// Largest stored magnitude of a smallest-three component (1/√2) per `i16` unit.
const TURN_SCALE: f32 = i16::MAX as f32 * std::f32::consts::SQRT_2;

/// `pose` at `tick`, quantized: positions to `step`, rotations as their three smallest
/// components with the largest made positive.
fn sample(tick: u32, (at, turn): (Vec3, Quat), step: f32) -> Sample {
    let q = turn.to_array();
    let largest = (0..4)
        .max_by(|&i, &j| q[i].abs().total_cmp(&q[j].abs()))
        .unwrap_or(3);
    let sign = if q[largest] < 0.0 { -1.0 } else { 1.0 };
    let mut rest = [0i16; 3];
    for (slot, i) in rest.iter_mut().zip((0..4).filter(|&i| i != largest)) {
        *slot = (q[i] * sign * TURN_SCALE).round() as i16;
    }
    let cell = |v: f32| (v / step).round() as i32;
    Sample {
        tick,
        at: [cell(at.x), cell(at.y), cell(at.z)],
        turn: rest,
        largest: largest as u8,
    }
}

/// A sample's position and rotation.
fn unpack(s: &Sample, step: f32) -> (Vec3, Quat) {
    let at = Vec3::new(s.at[0] as f32, s.at[1] as f32, s.at[2] as f32) * step;
    let largest = usize::from(s.largest.min(3));
    let mut q = [0.0f32; 4];
    let mut rest = s.turn.iter().map(|&v| f32::from(v) / TURN_SCALE);
    for (i, slot) in q.iter_mut().enumerate() {
        if i != largest {
            *slot = rest.next().unwrap_or(0.0);
        }
    }
    let sum: f32 = q.iter().map(|v| v * v).sum();
    q[largest] = (1.0 - sum).max(0.0).sqrt();
    (at, Quat::from_array(q).normalize())
}

fn bad(message: impl Into<String>) -> DestructionError {
    DestructionError::Cache(message.into())
}
