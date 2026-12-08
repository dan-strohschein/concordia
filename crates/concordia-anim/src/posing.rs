//! Posing a character by its skin, outside any world (M20 20.1, ADR-0420): one frame of a text,
//! draft or imported clip, with unkeyed overrides on top, for `anim.render`.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_api::{ApiError, ApiErrorKind, Engine};
use concordia_assets::{AssetDb, AssetKind, AssetRef, ClipData};
use concordia_core::math::{EulerRot, Quat, Vec3};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::clip::BoundClip;
use crate::clip_text::{Clip, ClipCurves};
use crate::key_methods::{clip_error, existing, invalid};
use crate::preview::{Previews, clip_pose, skin_skeleton};
use crate::source::SourcedPose;

/// Frames per second assumed for an imported clip that doesn't say.
pub const DEFAULT_IMPORTED_RATE: f32 = 30.0;

/// The clip a character is posed by.
#[derive(Debug, Clone, PartialEq)]
pub enum ClipInput {
    /// A saved `.clip.ron`.
    Path(String),
    /// An unsaved draft of a text clip.
    Draft(Box<Clip>),
    /// An imported clip (`asset:<id>#clip/<name>`).
    Imported(AssetRef),
}

/// A bone's local transform shown in place of the clip's (each part optional).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct BoneOverride {
    /// Local translation in metres.
    #[serde(default)]
    pub translation: Option<[f32; 3]>,
    /// Local rotation as Euler degrees about x, y and z (applied X, then Y, then Z).
    #[serde(default)]
    pub rotation: Option<[f32; 3]>,
    /// Local scale.
    #[serde(default)]
    pub scale: Option<[f32; 3]>,
}

/// What a character is posed with besides its clip.
#[derive(Debug, Clone, Copy)]
pub struct PoseInputs<'a> {
    /// The rig control clips (and `controls`) are solved through; defaults to the clip's.
    pub rig: Option<&'a AssetRef>,
    /// The frame (fractional frames interpolate).
    pub frame: f32,
    /// Control channel values over the clip's (`"<control>.<field>[.<axis>]"`).
    pub controls: &'a BTreeMap<String, f32>,
    /// Bone transforms over the clip's, by bone name.
    pub bones: &'a BTreeMap<String, BoneOverride>,
}

/// A posed character and where in its clip it is.
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterPose {
    /// The skeleton and its pose.
    pub pose: SourcedPose,
    /// The frame shown (wrapped when looping, else held).
    pub frame: f32,
    /// The clip's length in frames (0 without a clip).
    pub frames: f32,
    /// The clip's frames per second.
    pub rate: f32,
}

/// `skin`'s skeleton posed by `clip` (or its rest pose without one) with `inputs`' overrides.
pub fn pose_character(
    engine: &mut Engine,
    skin: &AssetRef,
    clip: Option<&ClipInput>,
    inputs: &PoseInputs<'_>,
) -> Result<CharacterPose, ApiError> {
    if !inputs.frame.is_finite() {
        return Err(invalid(format!("frame {} is not finite", inputs.frame)).at("/frame"));
    }
    let mut posed = match clip {
        None => rest_or_rig(engine, skin, inputs)?,
        Some(ClipInput::Path(path)) => {
            let text = existing(engine, path).map_err(|e| e.at("/clip"))?;
            text_pose(engine, skin, &text, path, inputs)?
        }
        Some(ClipInput::Draft(draft)) => text_pose(engine, skin, draft, "draft", inputs)?,
        Some(ClipInput::Imported(clip)) => imported_pose(engine, skin, clip, inputs.frame)?,
    };
    override_bones(&mut posed.pose, inputs.bones)?;
    Ok(posed)
}

/// The rest pose, or the rig solved with `controls` when there are some.
fn rest_or_rig(
    engine: &mut Engine,
    skin: &AssetRef,
    inputs: &PoseInputs<'_>,
) -> Result<CharacterPose, ApiError> {
    let pose = match (inputs.rig, inputs.controls.is_empty()) {
        (Some(rig), false) => rig_pose(engine, rig, skin, inputs.controls)?,
        _ => {
            let skeleton = skin_skeleton(engine, skin).map_err(|e| e.at("/mesh"))?;
            SourcedPose {
                pose: skeleton.rest_pose(),
                skeleton: Arc::new(skeleton),
            }
        }
    };
    Ok(CharacterPose {
        pose,
        frame: 0.0,
        frames: 0.0,
        rate: DEFAULT_IMPORTED_RATE,
    })
}

/// A text clip: control curves solved through the rig, or bone tracks sampled directly.
fn text_pose(
    engine: &mut Engine,
    skin: &AssetRef,
    clip: &Clip,
    name: &str,
    inputs: &PoseInputs<'_>,
) -> Result<CharacterPose, ApiError> {
    let curves = ClipCurves::new(clip).map_err(|e| clip_error(name, &e, "/clip"))?;
    let frame = curves.wrap_frame(inputs.frame);
    let rate = clip.rate as f32;
    let pose = if clip.curves.is_empty() {
        clip_pose(engine, skin, clip, frame / rate)?
    } else {
        let rig = inputs.rig.or(clip.rig.as_ref()).ok_or_else(|| {
            invalid(format!("{name} keys rig controls but names no rig")).at("/clip")
        })?;
        let mut channels: BTreeMap<String, f32> = curves
            .channels()
            .filter_map(|c| Some((c.to_owned(), curves.sample_frame(c, frame)?)))
            .collect();
        channels.extend(inputs.controls.iter().map(|(k, v)| (k.clone(), *v)));
        rig_pose(engine, rig, skin, &channels)?
    };
    Ok(CharacterPose {
        pose,
        frame,
        frames: clip.frames as f32,
        rate,
    })
}

/// `rig` on `skin` solved with `channels` set on its controls, through the rig module.
fn rig_pose(
    engine: &mut Engine,
    rig: &AssetRef,
    skin: &AssetRef,
    channels: &BTreeMap<String, f32>,
) -> Result<SourcedPose, ApiError> {
    let clip_rig = engine
        .state::<Arc<Previews>>()
        .and_then(|p| p.rig().cloned())
        .ok_or_else(|| {
            ApiError::new(
                ApiErrorKind::InvalidParams,
                "posing rig controls needs the [rig] module",
            )
        })?;
    clip_rig
        .pose_rig(engine, rig, skin, channels)
        .map_err(|e| invalid(format!("rig {rig} on skin {skin}: {e}")).at("/rig"))
}

/// An imported clip, wrapped into its length.
fn imported_pose(
    engine: &mut Engine,
    skin: &AssetRef,
    clip: &AssetRef,
    frame: f32,
) -> Result<CharacterPose, ApiError> {
    let skeleton = skin_skeleton(engine, skin).map_err(|e| e.at("/mesh"))?;
    let data: ClipData = engine
        .state_mut::<AssetDb>()
        .ok_or_else(|| invalid("imported clips need [assets]".to_owned()))?
        .load(clip, AssetKind::Clip)
        .map_err(|e| invalid(format!("clip {clip}: {e}")).at("/clip"))?;
    let bound =
        BoundClip::bind(&data, &skeleton).map_err(|e| invalid(e.to_string()).at("/clip"))?;
    let rate = data.frame_rate.unwrap_or(DEFAULT_IMPORTED_RATE);
    let frames = data.duration * rate;
    let shown = if frames > 0.0 {
        frame.rem_euclid(frames)
    } else {
        0.0
    };
    let mut pose = skeleton.rest_pose();
    bound
        .sample(shown / rate, &mut pose)
        .map_err(|e| invalid(e.to_string()).at("/clip"))?;
    Ok(CharacterPose {
        pose: SourcedPose {
            skeleton: Arc::new(skeleton),
            pose,
        },
        frame: shown,
        frames,
        rate,
    })
}

/// A rotation from Euler degrees about x, y and z, applied X, then Y, then Z about the fixed axes
/// (the convention of rig control channels and `BoneOverride`).
pub fn from_euler_degrees([x, y, z]: [f32; 3]) -> Quat {
    Quat::from_euler(
        EulerRot::ZYX,
        z.to_radians(),
        y.to_radians(),
        x.to_radians(),
    )
}

/// `q` as Euler degrees about x, y and z ([`from_euler_degrees`]'s inverse).
pub fn euler_degrees(q: Quat) -> [f32; 3] {
    let (z, y, x) = q.to_euler(EulerRot::ZYX);
    [x.to_degrees(), y.to_degrees(), z.to_degrees()]
}

/// Replaces the named bones' local transform parts; an unknown bone or a non-finite number is
/// refused.
fn override_bones(
    posed: &mut SourcedPose,
    bones: &BTreeMap<String, BoneOverride>,
) -> Result<(), ApiError> {
    for (name, part) in bones {
        let at = format!("/bones/{name}");
        let index = posed
            .skeleton
            .index_of(name)
            .ok_or_else(|| invalid(format!("the skeleton has no bone {name:?}")).at(&at))?;
        let finite = [part.translation, part.rotation, part.scale]
            .iter()
            .flatten()
            .flatten()
            .all(|v| v.is_finite());
        if !finite {
            return Err(invalid(format!("bone {name:?} has a non-finite value")).at(&at));
        }
        let Some(bone) = posed.pose.bones.get_mut(index) else {
            continue;
        };
        if let Some(t) = part.translation {
            bone.translation = Vec3::from(t);
        }
        if let Some(degrees) = part.rotation {
            bone.rotation = from_euler_degrees(degrees);
        }
        if let Some(s) = part.scale {
            bone.scale = Vec3::from(s);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::{Joint, Skeleton};
    use concordia_scene::builtin::Transform;

    fn posed() -> SourcedPose {
        let joints = vec![
            Joint {
                name: "root".to_owned(),
                parent: None,
                offset: Default::default(),
                rest: Transform::default(),
                inverse_bind: Default::default(),
            },
            Joint {
                name: "arm".to_owned(),
                parent: Some(0),
                offset: Default::default(),
                rest: Transform::default(),
                inverse_bind: Default::default(),
            },
        ];
        let skeleton = Skeleton::new(joints).unwrap();
        SourcedPose {
            pose: skeleton.rest_pose(),
            skeleton: Arc::new(skeleton),
        }
    }

    #[test]
    fn overrides_replace_only_the_parts_given() {
        let mut p = posed();
        let bones = BTreeMap::from([(
            "arm".to_owned(),
            BoneOverride {
                rotation: Some([0.0, 0.0, 90.0]),
                ..Default::default()
            },
        )]);
        override_bones(&mut p, &bones).unwrap();
        let arm = p.pose.bones[1];
        assert!(
            (arm.rotation
                .dot(Quat::from_rotation_z(90f32.to_radians()))
                .abs()
                - 1.0)
                .abs()
                < 1e-6
        );
        assert_eq!(arm.translation, Vec3::ZERO);
        assert_eq!(arm.scale, Vec3::ONE);
        assert_eq!(p.pose.bones[0], Transform::default());
    }

    #[test]
    fn euler_degrees_round_trip() {
        let degrees = [10.0, -35.0, 120.0];
        let back = euler_degrees(from_euler_degrees(degrees));
        for (a, b) in degrees.iter().zip(back) {
            assert!((a - b).abs() < 1e-3, "{degrees:?} → {back:?}");
        }
    }

    #[test]
    fn an_unknown_bone_is_refused_with_a_pointer() {
        let mut p = posed();
        let bones = BTreeMap::from([("tail".to_owned(), BoneOverride::default())]);
        let e = override_bones(&mut p, &bones).unwrap_err();
        assert_eq!(e.kind, ApiErrorKind::InvalidParams);
        assert_eq!(e.data.pointer.as_deref(), Some("/bones/tail"));
    }

    #[test]
    fn a_non_finite_override_is_refused() {
        let mut p = posed();
        let bones = BTreeMap::from([(
            "arm".to_owned(),
            BoneOverride {
                scale: Some([1.0, f32::NAN, 1.0]),
                ..Default::default()
            },
        )]);
        assert!(override_bones(&mut p, &bones).is_err());
    }
}
