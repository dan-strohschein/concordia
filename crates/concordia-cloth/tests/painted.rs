//! The painted maps in the solver (M8 8.16): the backstop keeps each vertex outside a sphere
//! behind its skinned place, stiffness loosens links through their compliance, and each vertex
//! damps at its own rate.

mod common;

use common::{N, sheet};
use concordia_assets::MeshData;
use concordia_cloth::{Cloth, ClothState, Map, Maps, SolverSettings, VertexMaps};
use concordia_core::math::{Quat, Vec3};

const DT: f32 = 1.0 / 60.0;

/// The hanging sheet as a simulation mesh: its top row skinned, the rest free (unbounded in
/// practice: 100 m) with mass 1.
fn sheet_mesh() -> MeshData {
    let s = sheet();
    MeshData {
        positions: s.positions.iter().map(|p| p.to_array()).collect(),
        indices: s.faces.iter().flatten().copied().collect(),
        ..MeshData::default()
    }
}

/// The sheet's maps: everything at its default but the max distance (top row 0, else 100 m)
/// and the mass (1 kg).
fn sheet_maps() -> Maps {
    let max_distance = (0..N * N)
        .map(|v| if v < N { 0.0 } else { 100.0 })
        .collect();
    Maps {
        max_distance: Map::PerVertex(max_distance),
        mass: Map::Uniform(1.0),
        ..Maps::default()
    }
}

fn resolved(maps: &Maps) -> VertexMaps {
    maps.resolve(N * N).unwrap()
}

fn painted(maps: &Maps, settings: &SolverSettings) -> Cloth {
    Cloth::from_sim(&sheet_mesh(), &resolved(maps), settings, None).unwrap()
}

/// The sheet through the unpainted path (one global damping rate, every link at full stiffness).
fn plain(settings: &SolverSettings) -> Cloth {
    let s = sheet();
    Cloth::from_sheet(&s.positions, &s.faces, &s.inv_masses, settings, None).unwrap()
}

/// Every tick's state, `ticks` ticks of `cloth` on a still skin.
fn run(cloth: &Cloth, ticks: u32, settings: &SolverSettings) -> Vec<ClothState> {
    run_on(cloth, ticks, settings, |rest| rest.to_vec())
}

fn run_on(
    cloth: &Cloth,
    ticks: u32,
    settings: &SolverSettings,
    skin: impl Fn(&[Vec3]) -> Vec<Vec3>,
) -> Vec<ClothState> {
    let skinned = skin(cloth.rest());
    let mut state = cloth.rest_state();
    state.positions = skinned.clone();
    state.skinned = skinned.clone();
    (0..ticks)
        .map(|_| {
            cloth.step(&mut state, &skinned, DT, settings).unwrap();
            state.clone()
        })
        .collect()
}

fn bits(state: &ClothState) -> Vec<u32> {
    state
        .positions
        .iter()
        .chain(&state.velocities)
        .flat_map(|v| v.to_array().map(f32::to_bits))
        .collect()
}

fn lowest(state: &ClothState) -> f32 {
    state.positions.iter().map(|p| p.y).fold(f32::MAX, f32::min)
}

/// The sheet's skinned normal is +z (its triangles wind that way), so gravity along -z pushes it
/// behind its skin.
fn pushed_behind() -> SolverSettings {
    SolverSettings {
        gravity: Vec3::new(0.0, -2.0, -9.81),
        ..SolverSettings::default()
    }
}

fn with_backstop(distance: f32, radius: f32) -> Maps {
    Maps {
        backstop_distance: Map::Uniform(distance),
        backstop_radius: Map::Uniform(radius),
        ..sheet_maps()
    }
}

/// How far inside its backstop sphere the deepest free vertex is (0 or less: all outside), for a
/// skin whose normal is `normal` everywhere.
fn deepest_inside(
    state: &ClothState,
    skinned: &[Vec3],
    normal: Vec3,
    (distance, radius): (f32, f32),
) -> f32 {
    state
        .positions
        .iter()
        .zip(skinned)
        .skip(N)
        .map(|(p, s)| radius - p.distance(*s - normal * (distance + radius)))
        .fold(f32::MIN, f32::max)
}

#[test]
fn backstop_keeps_vertices_outside_their_sphere() {
    let settings = pushed_behind();
    let free = run(&painted(&sheet_maps(), &settings), 120, &settings);
    let deepest = free
        .last()
        .unwrap()
        .positions
        .iter()
        .map(|p| p.z)
        .fold(0.0, f32::min);
    assert!(
        deepest < -0.2,
        "unbacked, the sheet falls behind its skin ({deepest} m)"
    );
    let (distance, radius) = (0.0, 0.02);
    let cloth = painted(&with_backstop(distance, radius), &settings);
    let rest = cloth.rest().to_vec();
    for (tick, state) in run(&cloth, 120, &settings).iter().enumerate() {
        let inside = deepest_inside(state, &rest, Vec3::Z, (distance, radius));
        assert!(
            inside <= 1e-5,
            "tick {tick}: a vertex is {inside} m inside its backstop"
        );
    }
}

#[test]
fn backstop_follows_the_skinned_normal() {
    // The skin turned a quarter about y: its normal is +x, and gravity along -x pushes behind it.
    let turn = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let settings = SolverSettings {
        gravity: turn * pushed_behind().gravity,
        ..SolverSettings::default()
    };
    let (distance, radius) = (0.01, 0.05);
    let cloth = painted(&with_backstop(distance, radius), &settings);
    let skin = |rest: &[Vec3]| rest.iter().map(|p| turn * *p).collect::<Vec<_>>();
    let skinned = skin(cloth.rest());
    let states = run_on(&cloth, 120, &settings, skin);
    for (tick, state) in states.iter().enumerate() {
        let inside = deepest_inside(state, &skinned, turn * Vec3::Z, (distance, radius));
        assert!(
            inside <= 1e-5,
            "tick {tick}: a vertex is {inside} m inside its backstop"
        );
    }
    let behind = states
        .last()
        .unwrap()
        .positions
        .iter()
        .map(|p| p.x)
        .fold(0.0, f32::min);
    assert!(
        behind < -0.005,
        "the sheet rests against the backstop, behind its skin ({behind})"
    );
}

#[test]
fn a_zero_backstop_radius_changes_nothing() {
    let settings = pushed_behind();
    let none = run(&painted(&sheet_maps(), &settings), 60, &settings);
    let far = run(&painted(&with_backstop(0.3, 0.0), &settings), 60, &settings);
    assert_eq!(bits(none.last().unwrap()), bits(far.last().unwrap()));
}

#[test]
fn stiffness_one_is_exactly_todays_solver() {
    let settings = SolverSettings {
        loose_compliance: 0.25,
        ..SolverSettings::default()
    };
    let maps = Maps {
        damping: Map::Uniform(settings.damping),
        ..sheet_maps()
    };
    let today = run(&plain(&settings), 120, &settings);
    let painted = run(&painted(&maps, &settings), 120, &settings);
    assert_eq!(bits(today.last().unwrap()), bits(painted.last().unwrap()));
}

/// The lowest point of the hanging sheet after two seconds, its links at `stiffness`.
fn sag(stiffness: f32) -> f32 {
    let settings = SolverSettings::default();
    let maps = Maps {
        stiffness: Map::Uniform(stiffness),
        ..sheet_maps()
    };
    let states = run(&painted(&maps, &settings), 120, &settings);
    5.0 - lowest(states.last().unwrap())
}

#[test]
fn lower_stiffness_stretches_more_under_gravity() {
    let sags = [1.0, 0.75, 0.5, 0.25].map(sag);
    for pair in sags.windows(2) {
        assert!(pair[1] > pair[0], "sag grows as stiffness falls: {sags:?}");
    }
    assert!(
        sags[3] - sags[0] > 0.01,
        "a quarter's stiffness sags visibly more: {sags:?}"
    );
}

#[test]
fn zero_stiffness_links_are_skipped() {
    let settings = SolverSettings {
        bend_compliance: Some(1e-3),
        ..SolverSettings::default()
    };
    let maps = Maps {
        stiffness: Map::Uniform(0.0),
        ..sheet_maps()
    };
    let last = run(&painted(&maps, &settings), 30, &settings)
        .pop()
        .unwrap();
    // Velocities come from each vertex's move, so they round differently at different heights
    // (about 1e-3 m/s over 240 substeps); a link still in force would hold its vertex up by m/s.
    let falling = last.velocities[N];
    for (v, velocity) in last.velocities.iter().enumerate().skip(N) {
        let gap = velocity.distance(falling);
        assert!(
            gap < 1e-2,
            "vertex {v} falls alone, like every free vertex ({gap} m/s off)"
        );
    }
    assert!(
        falling.y < -2.0,
        "free fall, not held up by the pinned row ({falling})"
    );
}

/// A sheet whose left half damps at `left` per second and right half at `right`, with no links
/// (stiffness 0) so each vertex falls on its own.
fn damped(left: f32, right: f32) -> ClothState {
    let settings = SolverSettings::default();
    let rates = (0..N * N)
        .map(|v| if v % N < N / 2 { left } else { right })
        .collect();
    let maps = Maps {
        stiffness: Map::Uniform(0.0),
        damping: Map::PerVertex(rates),
        ..sheet_maps()
    };
    run(&painted(&maps, &settings), 30, &settings)
        .pop()
        .unwrap()
}

#[test]
fn per_vertex_damping_slows_only_its_vertices() {
    let undamped = damped(0.0, 0.0);
    let half = damped(0.0, 5.0);
    for v in N..N * N {
        let (free, got) = (undamped.velocities[v], half.velocities[v]);
        if v % N < N / 2 {
            assert_eq!(got, free, "vertex {v} is undamped");
        } else {
            assert!(
                got.length() < 0.5 * free.length(),
                "vertex {v} is damped: {got} vs {free}"
            );
        }
    }
}

#[test]
fn a_uniform_damping_map_matches_the_old_global_rate() {
    let global = SolverSettings {
        damping: 0.37,
        ..SolverSettings::default()
    };
    let maps = Maps {
        damping: Map::Uniform(0.37),
        ..sheet_maps()
    };
    let today = run(&plain(&global), 60, &global);
    let painted_run = run(&painted(&maps, &global), 60, &global);
    assert_eq!(
        bits(today.last().unwrap()),
        bits(painted_run.last().unwrap())
    );
    // A garment's own rates win over the setting, which is for plain sheets.
    let other = SolverSettings {
        damping: 5.0,
        ..global
    };
    let ignored = run(&painted(&maps, &other), 60, &other);
    assert_eq!(bits(today.last().unwrap()), bits(ignored.last().unwrap()));
}

#[test]
fn maps_check_the_new_ranges() {
    let n = N * N;
    let check = |maps: Maps| maps.resolve(n).map(|_| ());
    let damping = |v: f32| Maps {
        damping: Map::Uniform(v),
        ..sheet_maps()
    };
    let stiffness = |v: f32| Maps {
        stiffness: Map::Uniform(v),
        ..sheet_maps()
    };
    assert!(
        check(damping(3.0)).is_ok(),
        "damping is a rate: more than 1 is fine"
    );
    let low = check(damping(-0.1)).unwrap_err().to_string();
    assert!(low.contains("damping"), "{low}");
    assert!(check(stiffness(1.0)).is_ok() && check(stiffness(0.0)).is_ok());
    let high = check(stiffness(1.5)).unwrap_err().to_string();
    assert!(high.contains("stiffness"), "{high}");
    let radius = Maps {
        backstop_radius: Map::Uniform(-0.01),
        ..sheet_maps()
    };
    assert!(
        check(radius)
            .unwrap_err()
            .to_string()
            .contains("backstop_radius")
    );
    assert_eq!(
        Maps::default().damping,
        Map::Uniform(0.1),
        "worn garments keep today's rate"
    );
}

#[test]
fn loose_compliance_is_checked() {
    for bad in [-1e-3, f32::NAN, f32::INFINITY] {
        let settings = SolverSettings {
            loose_compliance: bad,
            ..SolverSettings::default()
        };
        let error = settings.validate().unwrap_err().to_string();
        assert!(error.contains("loose_compliance"), "{bad}: {error}");
    }
}
