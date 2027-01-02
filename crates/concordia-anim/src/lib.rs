//! Concordia animation (M2 phase 2.4, ADR-0074): skeletons from imported skins, a hashed `Pose` per
//! character, clips bound by bone name and sampled per the glTF 2.0 specification, and players
//! advanced at Terra's fixed step in `FrameEnd`, blend graphs and state machines (2.4.3), and
//! `.clip.ron` text clips over shared keyed curves (M12 12.10a), the keyframe methods and
//! edit-world previews (M12 12.10b), and property tracks on reflected fields (M21 21.20).

mod attach;
mod bake;
mod bones;
mod clip;
mod clip_import;
mod clip_lengths;
mod clip_text;
mod clip_window;
pub mod curve;
mod edits;
mod error;
mod events;
mod fade;
mod graph;
mod graph_edits;
mod graph_eval;
mod graph_params;
mod graph_player;
mod graph_preview;
mod initial;
mod key_methods;
mod library;
mod methods;
mod module;
mod montage;
mod move_speed;
mod player;
mod pose;
mod posing;
mod presented;
mod preview;
mod processors;
mod property;
mod reads;
mod rig_view;
mod sampling;
mod skeleton;
mod skin;
mod source;
mod timeline;
mod tween;

pub use attach::{ATTACH, BoneAttachment, BoneOffset};
pub use bake::{CUBIC_LINE_TOLERANCE, bake_channel, bake_clip, bake_frames, rotation_angle};
pub use bones::{BONES, BonePoses, add_bones};
pub use clip::{BoundClip, PartSample, sample_channel, validate_clip};
pub use clip_import::{ClipBaker, ClipImporter, importers};
pub use clip_lengths::{CLIP_LENGTHS, add_clip_lengths};
pub use clip_text::{
    Axis, BoneTrack, CLIP_VERSION, ChannelName, ChannelNameError, Clip, ClipCurves, ClipDiagnostic,
    ClipDiagnosticKind, ClipEdit, ControlField, EditError, FIRST_TRACK, Firing, Key, KeyGroup,
    KeyedBone, LayerChannel, Notifies, PartKeys, describe as describe_clip, put_key, read_clip,
    write_clip,
};
pub use concordia_script_protocol::anim::ClipLibrary;
pub use concordia_script_protocol::tween::{
    Timeline, TimelineEvent, TimelinePause, TimelineProperty, TimelineTrack, TimelineValue,
    Timelines, TweenBuilder, TweenCallback, TweenControl, TweenFinished, TweenOp, TweenStep,
};
pub use edits::{
    AnimClipApply, AnimClipCopy, ClipApplyParams, ClipApplyResult, ClipCopyParams, ClipCopyResult,
};
pub use error::AnimError;
pub use events::{AnimEvent, AnimFinished, Crossing, MontageEnded, crossed_events, crossed_times};
pub use fade::BoundFade;
pub use graph::{BoundGraph, GraphSeed};
pub use graph_edits::{
    ANIMGRAPH_EXTENSION, AnimGraphApply, AnimGraphRead, AnimGraphValidate, GraphApplyParams,
    GraphApplyResult, GraphReadParams, GraphReadResult, GraphValidateParams, GraphValidateResult,
};
pub use graph_params::GraphParams;
pub use graph_player::{
    AnimGraphPlayer, AnimGraphState, ClipTimeline, ExpressionError, ExpressionResult, NodeState,
};
pub use graph_preview::{
    GraphInputs, GraphSessions, GraphSource, GraphStepped, MAX_ADVANCE, PREVIEW_STEP,
    resolve_graph, step_graph,
};
pub use initial::{InitialPose, PosedBone};
pub use key_methods::{
    AnimKeyDelete, AnimKeyGet, AnimKeySet, CLIP_EXTENSION, ChannelReport, KeyDeleteParams,
    KeyDeleteResult, KeyGetParams, KeyGetResult, KeySample, KeySetParams, KeySetResult, KeySpec,
    read_clip_file, set_keys,
};
pub use library::{AnimLibrary, LoadReport, load_skeleton, unskinned};
pub use methods::{
    AnimInspect, BoneReport, ClipReport, EventReport, ExpressionReport, GraphReport, InspectParams,
    InspectResult, NodeReport, ParameterReport, bone_reports, graph_report,
};
pub use module::AnimModule;
pub use montage::{AnimMontage, MONTAGE};
pub use move_speed::{MOVE_SPEED, MoveSpeed};
pub use player::{AnimPlayer, advance, reaches_end};
pub use pose::{
    Pose, PoseBlend, add_transform, blend_transform, matrix_transform, transform_matrix,
};
pub use posing::{
    BoneOverride, CharacterPose, ClipInput, DEFAULT_IMPORTED_RATE, PoseInputs, euler_degrees,
    from_euler_degrees, pose_character,
};
pub use presented::{PresentedPose, register_presentation};
pub use preview::{AnimPreview, ClipRig, PreviewParams, PreviewResult, Previews, clip_pose};
pub use processors::{CHUNK, POSE, SAMPLE, add_processors, insert_rest_poses};
pub use property::{
    BoundProperty, FieldCodecs, PROPERTIES, PropertySample, PropertyTarget, PropertyWriteError,
    add_property_writer, track_key, write_sample,
};
pub use reads::{
    AnimClipGet, AnimClips, AnimCurveSample, AnimSkeleton, BonePart, BoneRow, BoneSamples,
    ClipGetParams, ClipGetResult, ClipKind, ClipRow, ClipsParams, ClipsResult, CurveSampleParams,
    CurveSampleResult, EventRow, MAX_CURVE_SAMPLES, ResolvedClip, SkeletonBone, SkeletonParams,
    SkeletonResult, model_skin, resolve_clip,
};
pub use rig_view::{
    ControlKind, ControlShape, ControlShapeKind, RigView, RigViewSource, ViewChain, ViewControl,
};
pub use sampling::{bone_tracks, frame_time, sampled_clip};
pub use skeleton::{Joint, Skeleton, bind_mesh, model_matrix, skeleton_of};
pub use skin::{JointBounds, SkinnedVertices, joint_bounds, skin_vertices, skinned_bounds};
pub use source::{PoseSource, PoseSources, SourcedPose};
pub use tween::{Ease, PropertyTween, TWEEN, Transition, Tweens, add_tweens, ease};

/// Registers the animation components (`Pose`, `PresentedPose`, `InitialPose`, `AnimPlayer`,
/// `AnimGraphPlayer`, `AnimGraphState`, `BoneAttachment`, `Tweens`, `Timelines`, `ClipLibrary`, `AnimMontage`), the
/// `AnimEvent`, `AnimFinished`, `MontageEnded` and tween signals
/// and the `Clip` text model.
pub fn register_types(
    registry: &mut concordia_reflect::TypeRegistry,
) -> Result<(), concordia_reflect::RegistryError> {
    concordia_terra::register_component::<Pose>(registry)?;
    concordia_terra::register_component::<PresentedPose>(registry)?;
    concordia_terra::register_component::<InitialPose>(registry)?;
    concordia_terra::register_component::<AnimPlayer>(registry)?;
    concordia_terra::register_component::<AnimGraphPlayer>(registry)?;
    concordia_terra::register_component::<AnimGraphState>(registry)?;
    concordia_terra::register_component::<BoneAttachment>(registry)?;
    concordia_terra::register_component::<Tweens>(registry)?;
    concordia_terra::register_component::<AnimEvent>(registry)?;
    concordia_terra::register_component::<ClipLibrary>(registry)?;
    concordia_terra::register_component::<AnimMontage>(registry)?;
    concordia_terra::register_component::<MoveSpeed>(registry)?;
    concordia_terra::register_component::<AnimFinished>(registry)?;
    concordia_terra::register_component::<MontageEnded>(registry)?;
    concordia_terra::register_component::<Timelines>(registry)?;
    concordia_terra::register_component::<TweenControl>(registry)?;
    concordia_terra::register_component::<TweenStep>(registry)?;
    concordia_terra::register_component::<TweenCallback>(registry)?;
    concordia_terra::register_component::<TweenFinished>(registry)?;
    registry.register::<Clip>().map(|_| ())
}
