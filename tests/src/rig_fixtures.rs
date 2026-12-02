//! M12's gate characters (R8; M13 reuses the builder, R19): original CC0 figures made of capsule
//! and box segments, each skinned rigidly to one bone, coloured from a procedural palette, written
//! as `.glb` by `concordia_gen::glb::write_glb_model`. Deterministic on every platform: shapes and
//! clips use `libm` and `f64` scalar maths only, so the committed bytes regenerate exactly.
//!
//! - `mannequin`: a 22-bone biped with index fingers and thumbs, a looping 48-frame walk at 30 fps
//!   and a rest-pose idle;
//! - `strider`: a body on four three-bone legs;
//! - `reed`: a 12-segment stalk;
//! - `crane`: a base and a four-joint arm.

use std::path::{Path, PathBuf};

use concordia_assets::{ChannelPath, Interpolation, MeshData};
use concordia_gen::GenError;
use concordia_gen::glb::{
    GlbChannel, GlbClip, GlbJoint, GlbModel, GlbSkin, GlbTexture, write_glb_model,
};
use concordia_gen::mesh::{MeshRequest, build};
use glam::{DQuat, DVec3};

/// The characters' folder in the example project.
pub const CHARACTERS: &str = "assets/characters";
/// The walk's frames per second.
pub const WALK_FPS: u32 = 30;
/// The walk's frames per loop (frame 48 repeats frame 0).
pub const WALK_FRAMES: u32 = 48;
/// Palette swatch size in pixels.
const SWATCH: u32 = 4;
/// Capsule steps around and per hemisphere.
const SEGMENTS: u32 = 10;
const RINGS: u32 = 3;

/// The example project, `examples/m12-rig`.
pub fn project() -> PathBuf {
    crate::repo_root().join("examples/m12-rig")
}

/// What one bone's segment looks like (in model space at rest).
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// No geometry (a root or a grouping bone).
    None,
    /// A capsule from the bone's head to `tail`.
    Capsule {
        /// The far end.
        tail: [f32; 3],
        /// Radius.
        radius: f32,
    },
    /// A box of `size` centred at `center`.
    Box {
        /// Centre.
        center: [f32; 3],
        /// Full size.
        size: [f32; 3],
    },
}

/// One bone: its rest head in model space (rest rotations are the identity) and its segment.
#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    /// Unique name.
    pub name: String,
    /// Parent bone (earlier in the list).
    pub parent: Option<usize>,
    /// Rest position in model space.
    pub head: [f32; 3],
    /// Its segment.
    pub shape: Shape,
}

/// A character: bones, clips and a palette hue; [`Character::glb`] makes its file.
#[derive(Debug, Clone, PartialEq)]
pub struct Character {
    /// File stem (`<name>.glb`).
    pub name: String,
    /// Bones, parents first.
    pub bones: Vec<Bone>,
    /// Clips over the bones.
    pub clips: Vec<GlbClip>,
    /// The palette's first hue (0..1).
    pub hue: f32,
}

impl Character {
    /// A character with no bones yet.
    pub fn new(name: &str, hue: f32) -> Self {
        Self {
            name: name.to_owned(),
            bones: Vec::new(),
            clips: Vec::new(),
            hue,
        }
    }

    /// Adds a bone under `parent` (by name); its index.
    pub fn bone(
        &mut self,
        name: &str,
        parent: Option<&str>,
        head: [f32; 3],
        shape: Shape,
    ) -> usize {
        let parent = parent.map(|p| {
            self.index(p)
                .unwrap_or_else(|| panic!("{}: no parent bone {p}", self.name))
        });
        self.bones.push(Bone {
            name: name.to_owned(),
            parent,
            head,
            shape,
        });
        self.bones.len() - 1
    }

    /// The bone named `name`.
    pub fn index(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == name)
    }

    /// The skin: each bone's local translation from its parent's head, inverse binds at rest.
    pub fn skin(&self) -> Result<GlbSkin, GenError> {
        let joints = self
            .bones
            .iter()
            .map(|b| {
                let base = b.parent.map_or([0.0; 3], |p| self.bones[p].head);
                let local = std::array::from_fn(|i| b.head[i] - base[i]);
                GlbJoint::new(&b.name, b.parent, local)
            })
            .collect();
        GlbSkin::with_rest_inverse_binds(joints)
    }

    /// Every bone's segment in one mesh, rigidly skinned, UVs on the bone's palette swatch.
    pub fn mesh(&self) -> Result<MeshData, GenError> {
        let mut out = MeshData::default();
        for (j, bone) in self.bones.iter().enumerate() {
            if let Some(piece) = segment(bone)? {
                append(&mut out, &piece, j, self.swatch_uv(j));
            }
        }
        out.aabb = MeshData::compute_aabb(&out.positions);
        Ok(out)
    }

    /// The palette: one swatch per bone, in a row.
    pub fn texture(&self) -> GlbTexture {
        let n = self.bones.len() as u32;
        let (width, height) = (n * SWATCH, SWATCH);
        let colors: Vec<[u8; 3]> = (0..n).map(|i| swatch(self.hue, i)).collect();
        let rgba = (0..height)
            .flat_map(|_| (0..width).map(|x| x / SWATCH))
            .flat_map(|i| {
                let [r, g, b] = colors[i as usize];
                [r, g, b, 255]
            })
            .collect();
        GlbTexture {
            name: self.name.clone(),
            width,
            height,
            rgba,
        }
    }

    /// The `.glb` bytes.
    pub fn glb(&self) -> Result<Vec<u8>, GenError> {
        let (skin, mesh, texture) = (self.skin()?, self.mesh()?, self.texture());
        write_glb_model(&GlbModel {
            mesh: &mesh,
            skin: Some(&skin),
            clips: &self.clips,
            base_color: Some(&texture),
        })
    }

    /// The centre of bone `j`'s swatch.
    fn swatch_uv(&self, j: usize) -> [f32; 2] {
        [(j as f32 + 0.5) / self.bones.len() as f32, 0.5]
    }
}

/// Bone `j`'s colour: hues a golden-ratio step apart, soft saturation (arithmetic only).
fn swatch(hue: f32, j: u32) -> [u8; 3] {
    let h = (hue + j as f32 * 0.618_034).fract() * 6.0;
    let (s, v) = (0.45, 0.85);
    let channel = |offset: f32| {
        let k = (offset + h) % 6.0;
        let ramp = (k.min(4.0 - k)).clamp(0.0, 1.0);
        let c = v - v * s * ramp;
        (c * 255.0).round() as u8
    };
    [channel(5.0), channel(3.0), channel(1.0)]
}

/// Bone `bone`'s segment in model space, or `None`.
fn segment(bone: &Bone) -> Result<Option<MeshData>, GenError> {
    match &bone.shape {
        Shape::None => Ok(None),
        Shape::Box { center, size } => {
            let mut cube = concordia_assets::shapes::cube(*size);
            for p in &mut cube.positions {
                *p = std::array::from_fn(|i| p[i] + center[i]);
            }
            Ok(Some(cube))
        }
        Shape::Capsule { tail, radius } => capsule(bone.head, *tail, *radius).map(Some),
    }
}

/// A capsule from `head` to `tail`: `concordia-gen`'s, turned from +Y and moved in `f64`.
fn capsule(head: [f32; 3], tail: [f32; 3], radius: f32) -> Result<MeshData, GenError> {
    let (a, b) = (to_d(head), to_d(tail));
    let length = (b - a).length();
    let height = (length - 2.0 * f64::from(radius)).max(0.0) as f32;
    let mut mesh = build(
        &MeshRequest::Capsule {
            radius,
            height,
            segments: SEGMENTS,
            rings: RINGS,
        },
        0,
    )?;
    let turn = DQuat::from_rotation_arc(DVec3::Y, (b - a) / length);
    let mid = (a + b) * 0.5;
    let f32s = |v: DVec3| v.as_vec3().to_array();
    for p in &mut mesh.positions {
        *p = f32s(turn * to_d(*p) + mid);
    }
    for n in &mut mesh.normals {
        *n = f32s(turn * to_d(*n));
    }
    for t in &mut mesh.tangents {
        let [x, y, z] = f32s(turn * to_d([t[0], t[1], t[2]]));
        *t = [x, y, z, t[3]];
    }
    Ok(mesh)
}

fn to_d(v: [f32; 3]) -> DVec3 {
    DVec3::new(f64::from(v[0]), f64::from(v[1]), f64::from(v[2]))
}

/// Appends `piece` to `out`, every vertex weighted fully to joint `j` with UV `uv`.
fn append(out: &mut MeshData, piece: &MeshData, j: usize, uv: [f32; 2]) {
    let base = out.positions.len() as u32;
    let n = piece.positions.len();
    out.positions.extend_from_slice(&piece.positions);
    out.normals.extend_from_slice(&piece.normals);
    out.tangents.extend_from_slice(&piece.tangents);
    out.uv0.extend(std::iter::repeat_n(uv, n));
    out.joints
        .extend(std::iter::repeat_n([j as u16, 0, 0, 0], n));
    out.weights
        .extend(std::iter::repeat_n([1.0, 0.0, 0.0, 0.0], n));
    out.indices.extend(piece.indices.iter().map(|i| i + base));
}

/// Mirrors a left-side position (+X) to the right.
fn mirror([x, y, z]: [f32; 3]) -> [f32; 3] {
    [-x, y, z]
}

/// The 22-bone biped, 1.8 m tall, facing +Z, arms down; walk and idle clips.
pub fn mannequin() -> Character {
    let mut c = Character::new("mannequin", 0.08);
    let cap = |tail, radius| Shape::Capsule { tail, radius };
    c.bone("root", None, [0.0, 0.0, 0.0], Shape::None);
    c.bone(
        "pelvis",
        Some("root"),
        [0.0, 0.95, 0.0],
        Shape::Box {
            center: [0.0, 0.98, 0.0],
            size: [0.32, 0.16, 0.18],
        },
    );
    c.bone(
        "spine_1",
        Some("pelvis"),
        [0.0, 1.06, 0.0],
        cap([0.0, 1.27, 0.0], 0.12),
    );
    c.bone(
        "spine_2",
        Some("spine_1"),
        [0.0, 1.27, 0.0],
        cap([0.0, 1.5, 0.0], 0.15),
    );
    c.bone(
        "neck",
        Some("spine_2"),
        [0.0, 1.5, 0.0],
        cap([0.0, 1.6, 0.0], 0.05),
    );
    c.bone(
        "head",
        Some("neck"),
        [0.0, 1.6, 0.0],
        cap([0.0, 1.82, 0.02], 0.1),
    );
    for (side, flip) in [("l", false), ("r", true)] {
        let at = |p: [f32; 3]| if flip { mirror(p) } else { p };
        let n = |bone: &str| format!("{bone}_{side}");
        let parent = |bone: &str| format!("{bone}_{side}");
        c.bone(
            &n("thigh"),
            Some("pelvis"),
            at([0.1, 0.92, 0.0]),
            cap(at([0.1, 0.5, 0.0]), 0.07),
        );
        c.bone(
            &n("shin"),
            Some(&parent("thigh")),
            at([0.1, 0.5, 0.0]),
            cap(at([0.1, 0.08, 0.0]), 0.055),
        );
        c.bone(
            &n("foot"),
            Some(&parent("shin")),
            at([0.1, 0.08, 0.0]),
            cap(at([0.1, 0.03, 0.17]), 0.045),
        );
        c.bone(
            &n("upper_arm"),
            Some("spine_2"),
            at([0.2, 1.45, 0.0]),
            cap(at([0.22, 1.17, 0.0]), 0.05),
        );
        c.bone(
            &n("forearm"),
            Some(&parent("upper_arm")),
            at([0.22, 1.17, 0.0]),
            cap(at([0.24, 0.9, 0.0]), 0.04),
        );
        c.bone(
            &n("hand"),
            Some(&parent("forearm")),
            at([0.24, 0.9, 0.0]),
            cap(at([0.24, 0.83, 0.0]), 0.035),
        );
        c.bone(
            &n("index"),
            Some(&parent("hand")),
            at([0.24, 0.83, 0.015]),
            cap(at([0.24, 0.74, 0.015]), 0.012),
        );
        c.bone(
            &n("thumb"),
            Some(&parent("hand")),
            at([0.24, 0.87, 0.04]),
            cap(at([0.24, 0.8, 0.07]), 0.013),
        );
    }
    let walk = walk(&c);
    let idle = idle(&c);
    c.clips = vec![idle, walk];
    c
}

/// Step `k` of `n` around a turn (radians); step `n` is step 0 again, so loops close exactly.
fn phase(k: u32, n: u32) -> f32 {
    std::f32::consts::TAU * (k % n) as f32 / n as f32
}

/// A rotation of `angle` about +X, xyzw.
fn about_x(angle: f32) -> [f32; 4] {
    [libm::sinf(angle / 2.0), 0.0, 0.0, libm::cosf(angle / 2.0)]
}

/// A rotation channel on `bone` keyed at every walk frame.
fn swing(c: &Character, bone: &str, angle: impl Fn(f32) -> f32) -> GlbChannel {
    let frames = 0..=WALK_FRAMES;
    GlbChannel {
        joint: c.index(bone).expect("a mannequin bone"),
        path: ChannelPath::Rotation,
        interpolation: Interpolation::Linear,
        times: frames.clone().map(|k| k as f32 / WALK_FPS as f32).collect(),
        values: frames
            .flat_map(|k| about_x(angle(phase(k, WALK_FRAMES))))
            .collect(),
    }
}

/// The looping walk: legs and arms swing in opposition, knees bend, the pelvis bobs twice a loop.
fn walk(c: &Character) -> GlbClip {
    use std::f32::consts::PI;
    let mut channels = Vec::new();
    for (side, offset) in [("l", 0.0), ("r", PI)] {
        let bone = |b: &str| format!("{b}_{side}");
        channels.push(swing(c, &bone("thigh"), |p| -0.45 * libm::sinf(p + offset)));
        channels.push(swing(c, &bone("shin"), |p| {
            0.3 * (1.0 + libm::sinf(p + offset - PI / 2.0))
        }));
        channels.push(swing(c, &bone("upper_arm"), |p| {
            0.35 * libm::sinf(p + offset)
        }));
        channels.push(swing(c, &bone("forearm"), |p| {
            -0.25 - 0.1 * libm::sinf(p + offset)
        }));
    }
    let frames = 0..=WALK_FRAMES;
    channels.push(GlbChannel {
        joint: c.index("pelvis").expect("a pelvis"),
        path: ChannelPath::Translation,
        interpolation: Interpolation::Linear,
        times: frames.clone().map(|k| k as f32 / WALK_FPS as f32).collect(),
        values: frames
            .flat_map(|k| {
                [
                    0.0,
                    0.95 + 0.02 * libm::cosf(2.0 * phase(k, WALK_FRAMES)),
                    0.0,
                ]
            })
            .collect(),
    });
    GlbClip {
        name: "walk".to_owned(),
        channels,
    }
}

/// The idle: every bone held at its rest rotation for one second.
fn idle(c: &Character) -> GlbClip {
    let channels = (0..c.bones.len())
        .map(|joint| GlbChannel {
            joint,
            path: ChannelPath::Rotation,
            interpolation: Interpolation::Step,
            times: vec![0.0, 1.0],
            values: [[0.0, 0.0, 0.0, 1.0]; 2].concat(),
        })
        .collect();
    GlbClip {
        name: "idle".to_owned(),
        channels,
    }
}

/// A box body on four three-bone legs that bend up and out, then down to the ground.
pub fn strider() -> Character {
    let mut c = Character::new("strider", 0.55);
    c.bone(
        "body",
        None,
        [0.0, 0.7, 0.0],
        Shape::Box {
            center: [0.0, 0.72, 0.0],
            size: [0.6, 0.22, 0.9],
        },
    );
    for (leg, x, z) in [
        ("fl", 1.0, 1.0),
        ("fr", -1.0, 1.0),
        ("bl", 1.0, -1.0),
        ("br", -1.0, -1.0),
    ] {
        let at = |p: [f32; 3]| [p[0] * x, p[1], p[2] * z];
        let names = ["upper", "lower", "foot"].map(|b| format!("leg_{leg}_{b}"));
        let points = [
            [0.28, 0.7, 0.35],
            [0.62, 0.86, 0.45],
            [0.82, 0.1, 0.5],
            [0.84, 0.0, 0.52],
        ]
        .map(at);
        let radii = [0.05, 0.04, 0.03];
        for k in 0..3 {
            let parent = if k == 0 {
                "body".to_owned()
            } else {
                names[k - 1].clone()
            };
            c.bone(
                &names[k],
                Some(&parent),
                points[k],
                Shape::Capsule {
                    tail: points[k + 1],
                    radius: radii[k],
                },
            );
        }
    }
    c
}

/// Twelve stacked segments, 0.25 m each, tapering from 4 cm to 1.5 cm.
pub fn reed() -> Character {
    let mut c = Character::new("reed", 0.3);
    for k in 0..12u8 {
        let y = f32::from(k) * 0.25;
        let parent = (k > 0).then(|| format!("seg_{:02}", k - 1));
        c.bone(
            &format!("seg_{k:02}"),
            parent.as_deref(),
            [0.0, y, 0.0],
            Shape::Capsule {
                tail: [0.0, y + 0.25, 0.0],
                radius: 0.04 - 0.025 * f32::from(k) / 11.0,
            },
        );
    }
    c
}

/// A base block and a four-joint arm: up, out, out, then a hook down.
pub fn crane() -> Character {
    let mut c = Character::new("crane", 0.75);
    c.bone(
        "base",
        None,
        [0.0, 0.0, 0.0],
        Shape::Box {
            center: [0.0, 0.15, 0.0],
            size: [0.6, 0.3, 0.6],
        },
    );
    let points = [
        [0.0, 0.3, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 0.8],
        [0.0, 1.0, 1.4],
        [0.0, 0.8, 1.4],
    ];
    let radii = [0.08, 0.06, 0.05, 0.04];
    for k in 0..4 {
        let parent = if k == 0 {
            "base".to_owned()
        } else {
            format!("joint_{k}")
        };
        c.bone(
            &format!("joint_{}", k + 1),
            Some(&parent),
            points[k],
            Shape::Capsule {
                tail: points[k + 1],
                radius: radii[k],
            },
        );
    }
    c
}

/// Every gate character, with its expected bone count.
pub fn characters() -> [(Character, usize); 4] {
    [
        (mannequin(), 22),
        (strider(), 13),
        (reed(), 12),
        (crane(), 5),
    ]
}

/// `<project>/assets/characters/<name>.glb`.
pub fn glb_path(project: &Path, name: &str) -> PathBuf {
    project.join(CHARACTERS).join(format!("{name}.glb"))
}

/// Writes every character's `.glb` into `project` (sidecars are the importer's).
pub fn write_all(project: &Path) -> crate::scene_build::Result<()> {
    std::fs::create_dir_all(project.join(CHARACTERS))?;
    for (character, _) in characters() {
        std::fs::write(glb_path(project, &character.name), character.glb()?)?;
    }
    Ok(())
}
