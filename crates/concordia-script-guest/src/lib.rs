//! The guest SDK for Concordia gameplay modules (ADR-0062).
//!
//! A module is a type implementing [`Module`]: `describe` declares its components, signals,
//! traits and processors; `run` handles one processor's batch for one tick through a
//! [`RunCtx`]. Component types are ordinary `#[derive(Reflect)]` Rust types. The same code
//! builds natively (the in-process and native backends) and for `wasm32-wasip2`, where
//! [`export_module!`] binds it to the WIT world `concordia:game/gameplay`.
//!
//! Modules keep no state between runs: on WASM every run gets a fresh instance. Use
//! [`math`] (libm) for transcendental functions so native and WASM builds agree bit for bit.

pub use concordia_core::id::EntityId;
pub use concordia_core::rng::SimRng;
pub use concordia_script_protocol as protocol;
pub use concordia_script_protocol::{ModuleDesc, Phase, Target, TraitDesc};

mod ctx;
mod describe;
pub mod image;
pub mod json;
pub mod material;
mod mesh;
#[doc(hidden)]
pub mod native;
pub mod noise;
pub mod physics;
pub mod scene;

/// The engine's particle effect types (Sparx's own, M21 21.40): spawn and drive effects with
/// [`RunCtx::spawn_effect`] and its kin.
pub mod vfx {
    pub use concordia_script_protocol::vfx::{
        AttrType, EffectCull, EffectFinish, ParamValue, Value, VfxBurst, VfxEffect, VfxReset,
    };
}

/// The engine's UI components and signals (`concordia-ui`'s own types, M21 21.37): build widget
/// trees with [`Widget`] and [`RunCtx::create_widget`].
pub mod ui {
    pub use concordia_script_protocol::ui::*;
}
mod surfaces;

/// The engine's audio components and signals (`concordia-audio`'s own types, M21 21.38): play
/// sounds with [`RunCtx::play_sound_2d`], [`RunCtx::play_sound_at_location`] and
/// [`RunCtx::spawn_sound_attached`], and follow them through `AudioPlayback`.
pub mod audio {
    pub use concordia_script_protocol::audio::*;
}

/// Regular expressions for translated `RegEx` (M21 21.29): the `regex` crate, pure Rust, so
/// matches are the same natively and on WASM.
pub use regex;

#[doc(hidden)]
pub use concordia_script_abi as abi;

pub use concordia_core::transient::{TransientId, TransientKind};
pub use concordia_script_protocol::action::{ActionRejected, PredictedActions, StartAction};
pub use concordia_script_protocol::anim::{
    AnimEvent, AnimFinished, AnimGraphPlayer, AnimMontage, AnimPlayer, BoneAttachment, BoneOffset,
    ClipLibrary, ClipTimeline, DEFAULT_SLOT, MontageEnded, QueuedClip,
};
pub use concordia_script_protocol::asset::array::{ArrayLayout, TextureArray, layout_name};
pub use concordia_script_protocol::asset::values::MaterialValues;
pub use concordia_script_protocol::asset::{
    InstanceData, InstanceEdit, MeshArrays, MeshPatch, Param, ParamValue, PixelFormat,
    TextureImage, TexturePatch,
};
pub use concordia_script_protocol::body::{CollisionExceptions, MoveInput, SleepChanged, Teleport};
pub use concordia_script_protocol::cursor::{CursorOut, CursorOver, CursorOverEvents, NotPickable};
pub use concordia_script_protocol::data::{
    CLASS_KEY, DataDoc, DataDocError, DataObject, DataValue,
};
pub use concordia_script_protocol::date::CivilTime;
pub use concordia_script_protocol::date::DateTime;
pub use concordia_script_protocol::input::{
    ActionEvent, ActionKind, ActionState, ActionValue, ConsumeRule, CursorMode, DeviceFilter,
    EditKey, GamepadAxis, GamepadButton, GamepadState, InputActions, InputButton, InputDevices,
    InputEvent, InputListener, InputMessage, KeyCode, ListenerStage, Modifier, MouseButton,
    ScreenView, TextInput, TriggerEvent,
};
pub use concordia_script_protocol::input_map::{InputMapEdit, InputMapOp};
pub use concordia_script_protocol::level::LevelInfo;
pub use concordia_script_protocol::log::LogLevel;
pub use concordia_script_protocol::mesh::{MeshInfo, MeshNode, MeshSurface, SkinBind, SkinInfo};
pub use concordia_script_protocol::meta::NodeMeta;
pub use concordia_script_protocol::overlap::{OverlapBegan, OverlapEnded, OverlapEvents};
pub use concordia_script_protocol::overlay::MaterialOverlay;
pub use concordia_script_protocol::prefab::{PrefabOverride, SpawnTransform};
pub use concordia_script_protocol::query::NavRoute;
pub use concordia_script_protocol::query::{
    BonePose, BoneSpace, GameClock, OverlapQuery, QueryFilter, QueryShape, TraceHit, TraceQuery,
};
pub use concordia_script_protocol::reference::AssetRef;
pub use concordia_script_protocol::registry::{AssetEntry, AssetQuery, TEXT_CLASS};
pub use concordia_script_protocol::report::{MachineFacts, UserFileEntry, UserFiles};
pub use concordia_script_protocol::save::{
    SaveCache, SaveData, SaveFormat, UserSettings, UserSlots, WindowMode,
};
pub use concordia_script_protocol::subsystem::{SubsystemDesc, SubsystemScope};
pub use concordia_script_protocol::tween::{
    Ease, PropertyTween, Timeline, TimelinePause, Timelines, Transition, TweenBuilder,
    TweenCallback, TweenControl, TweenFinished, TweenOp, TweenStep,
};
pub use ctx::prefab::SpawnOptions;
pub use ctx::widget::{MAX_WIDGETS, Widget};
pub use ctx::{Lookup, RunCtx, TextureArrayRef, run_module, run_module_in, value};
pub use describe::{ProcessorBuilder, describe_type, processor};
pub use mesh::MeshBuilder;
pub use surfaces::{Surface, SurfaceMesh};

/// Deterministic float math (libm), identical on every target.
pub mod math {
    pub use libm::*;
}

/// A gameplay module.
pub trait Module {
    /// Declares the module's types, traits and processors.
    fn describe() -> ModuleDesc;

    /// Runs processor `processor` once for this tick. An error discards the run's output and
    /// disables the processor.
    fn run(processor: &str, ctx: &mut RunCtx<'_>) -> Result<(), String>;
}

#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub mod wasm;
#[cfg(target_arch = "wasm32")]
mod wasm_assets;
#[cfg(target_arch = "wasm32")]
mod wasm_queries;
#[cfg(target_arch = "wasm32")]
mod wasm_save;

/// Exports `$module` (a [`Module`]): on `wasm32`, as the component's `concordia:game/gameplay`
/// world; natively, when the module crate's own `dylib` feature is on, as a native module
/// library (the `concordia_module_v1` C ABI, ADR-0061). A plain `rlib` build exports no C
/// symbols, so several modules can be linked statically into one binary: a packaged game's player
/// links each by the crate's `ConcordiaModule` alias, so invoke this at the crate root (M19 19.5).
#[macro_export]
macro_rules! export_module {
    ($module:ty) => {
        /// The crate's gameplay module, for linking it statically.
        pub type ConcordiaModule = $module;

        #[cfg(target_arch = "wasm32")]
        const _: () = {
            struct __ConcordiaGuest;
            impl $crate::wasm::bindings::Guest for __ConcordiaGuest {
                fn describe() -> $crate::wasm::bindings::concordia::game::types::ModuleDesc {
                    $crate::wasm::describe::<$module>()
                }
                fn run(
                    processor: ::std::string::String,
                    ctx: $crate::wasm::bindings::concordia::game::types::TickContext,
                    batch: $crate::wasm::bindings::concordia::game::types::Batch,
                ) -> ::std::result::Result<
                    $crate::wasm::bindings::concordia::game::types::RunOutput,
                    ::std::string::String,
                > {
                    $crate::wasm::run_gameplay::<$module>(&processor, ctx, batch)
                }
            }
            $crate::wasm::bindings::export!(
                __ConcordiaGuest with_types_in $crate::wasm::bindings
            );
        };

        #[allow(unexpected_cfgs)]
        const _: () = {
            #[cfg(all(not(target_arch = "wasm32"), feature = "dylib"))]
            $crate::abi::export_entry!($crate::native::Adapter<$module>);
        };
    };
}
