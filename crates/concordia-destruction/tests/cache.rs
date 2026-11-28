//! The destruction cache's format (M8 8.6, ADR-0181): every part's transform per tick, quantized
//! and thinned to what interpolation can't recover, with keyframes of velocity and fragment state.

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_destruction::Fragment;
use concordia_destruction::cache::{CACHE_VERSION, Cache, CacheSpec, PartState, Recorder};
use concordia_scene::builtin::{Transform, Velocity};

const RATE: u32 = 60;

fn id(n: u128) -> EntityId {
    format!("0193a1c2-7e40-7000-8000-{n:012x}").parse().unwrap()
}

fn fragment(pieces: Vec<u32>, damage: f32) -> Fragment {
    Fragment {
        recipe: "breakables/wall.breakable.ron".into(),
        anchors: Vec::new(),
        impact_radius: 1.0,
        pieces,
        damage: vec![damage; 3],
        broken: Vec::new(),
    }
}

/// Where a part is at `tick`: falling from `y0` under gravity while drifting and spinning.
fn falling(tick: u32, y0: f32, drift: f32, spin: f32) -> (Transform, Velocity) {
    let t = tick as f32 / RATE as f32;
    let transform = Transform {
        translation: Vec3::new(drift * t, y0 - 4.9 * t * t, 0.0),
        rotation: Quat::from_rotation_z(spin * t) * Quat::from_rotation_x(0.3),
        scale: Vec3::ONE,
    };
    let velocity = Velocity {
        linear: Vec3::new(drift, -9.8 * t, 0.0),
        angular: Vec3::new(0.0, 0.0, spin),
    };
    (transform, velocity)
}

fn part(id: EntityId, pieces: Vec<u32>, (transform, velocity): (Transform, Velocity)) -> PartState {
    let damage = transform.translation.y;
    PartState {
        id,
        transform,
        velocity,
        fragment: fragment(pieces, damage),
    }
}

/// A whole wall falling for 50 ticks, then two parts for 150 more (one drifting and spinning).
fn collapse(spec: CacheSpec) -> (Cache, Vec<Vec<PartState>>) {
    let mut recorder = Recorder::new(spec, RATE).unwrap();
    let mut ticks = Vec::new();
    for tick in 0..200 {
        let parts = match tick < 50 {
            true => vec![part(id(1), vec![0, 1, 2], falling(tick, 10.0, 0.0, 0.0))],
            false => vec![
                part(id(2), vec![0, 1], falling(tick, 10.0, 0.0, 0.0)),
                part(id(3), vec![2], falling(tick, 10.0, 1.5, 4.0)),
            ],
        };
        recorder.push(parts.clone());
        ticks.push(parts);
    }
    (recorder.finish(), ticks)
}

#[test]
fn every_recorded_tick_plays_back_within_the_step_and_angle() {
    let spec = CacheSpec::default();
    let (cache, ticks) = collapse(spec);
    assert_eq!(cache.ticks, 200);
    for (tick, want) in ticks.iter().enumerate() {
        let got = cache.at(tick as u32);
        let ids: Vec<_> = got.iter().map(|p| p.id).collect();
        let want_ids: Vec<_> = want.iter().map(|p| p.id).collect();
        assert_eq!(ids, want_ids, "tick {tick}: the parts alive");
        for (g, w) in got.iter().zip(want) {
            assert_eq!(g.pieces, w.fragment.pieces.as_slice());
            let off = g.transform.translation.distance(w.transform.translation);
            assert!(off <= spec.step, "tick {tick} {}: {off} m off", g.id);
            let turn = g.transform.rotation.angle_between(w.transform.rotation);
            assert!(turn <= spec.angle, "tick {tick} {}: {turn} rad off", g.id);
            assert_eq!(g.transform.scale, w.transform.scale);
        }
    }
    assert!(cache.at(200).is_empty(), "past the end nothing is cached");
}

#[test]
fn samples_are_kept_only_where_interpolation_misses() {
    let kept = |at: fn(f32) -> Vec3| {
        let mut recorder = Recorder::new(CacheSpec::default(), RATE).unwrap();
        for tick in 0..120 {
            let transform = Transform {
                translation: at(tick as f32 / RATE as f32),
                ..Transform::default()
            };
            recorder.push(vec![part(id(1), vec![0], (transform, Velocity::default()))]);
        }
        recorder.finish().samples()
    };
    let ends_and_keyframe = 3;
    assert_eq!(kept(|_| Vec3::ONE), ends_and_keyframe, "at rest");
    assert_eq!(
        kept(|t| Vec3::new(2.0 * t, 1.0, 0.0)),
        ends_and_keyframe,
        "steady"
    );
    let (falling, _) = collapse(CacheSpec::default());
    assert!(
        falling.samples() < 350,
        "a fall keeps most ticks, but not all 350 part-ticks: {}",
        falling.samples()
    );
}

#[test]
fn keyframes_hold_velocity_and_fragment_at_each_checkpoint_and_first_tick() {
    let (cache, ticks) = collapse(CacheSpec::default());
    let state = |tick: usize, who: EntityId| ticks[tick].iter().find(|p| p.id == who).cloned();
    // The whole wall: tick 0 only (it is gone before tick 60).
    let k = cache.keyframe(id(1), 30).unwrap();
    let want = state(0, id(1)).unwrap();
    assert_eq!(
        (k.tick, k.velocity, &k.fragment),
        (0, want.velocity, &want.fragment)
    );
    assert!(
        cache.keyframe(id(1), 60).is_none(),
        "the whole is gone by then"
    );
    // A part born at tick 50 has a keyframe there, then at 60, 120 and 180.
    assert!(cache.keyframe(id(3), 49).is_none());
    for (at, key) in [(50, 50), (59, 50), (60, 60), (130, 120), (199, 180)] {
        let k = cache.keyframe(id(3), at).unwrap();
        let want = state(key as usize, id(3)).unwrap();
        assert_eq!(k.tick, key, "at {at}");
        assert_eq!(k.velocity, want.velocity, "at {at}");
        assert_eq!(k.fragment, want.fragment, "at {at}");
    }
}

#[test]
fn caches_encode_and_decode_and_refuse_other_versions() {
    let (cache, _) = collapse(CacheSpec::default());
    let bytes = cache.encode().unwrap();
    assert_eq!(Cache::decode(&bytes).unwrap(), cache);
    // The version leads the encoding (a one-byte varint while it is below 128).
    assert_eq!(bytes[0], CACHE_VERSION as u8);
    let mut other = bytes.clone();
    other[0] += 1;
    let err = Cache::decode(&other).unwrap_err();
    assert!(err.to_string().contains("version"), "{err}");
    assert!(Cache::decode(b"not a cache").is_err());
}

#[test]
fn bad_specs_are_errors() {
    let ok = CacheSpec::default();
    for bad in [
        CacheSpec { step: 0.0, ..ok },
        CacheSpec {
            step: f32::NAN,
            ..ok
        },
        CacheSpec { angle: -1.0, ..ok },
        CacheSpec {
            checkpoint_every: 0,
            ..ok
        },
    ] {
        assert!(Recorder::new(bad, RATE).is_err(), "{bad:?}");
    }
    assert!(Recorder::new(ok, 0).is_err(), "rate 0");
}
