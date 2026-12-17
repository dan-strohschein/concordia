//! Gameplay's audio requests: hashed simulation state (ADR-0066). Voices and the mixer live
//! outside the world. The types live in `concordia-script-protocol` (M21 21.38) so gameplay
//! scripts use them as they are; they are re-exported here where they always were.

use concordia_reflect::{RegistryError, TypeRegistry};
use concordia_terra::register_component;

pub use concordia_script_protocol::audio::{
    AnimEventCues, AudioEmitter, AudioFinished, AudioListener, AudioPlayback, PlayCue, SetBusGain,
    SetBusMute, SetCuePitch, SoundVoice, StopCue,
};

/// Registers the audio components and signals, plus `Cue` and `BusLayout` (for `schema.get`).
pub fn register_types(registry: &mut TypeRegistry) -> Result<(), RegistryError> {
    register_component::<AudioEmitter>(registry)?;
    register_component::<AudioListener>(registry)?;
    register_component::<AnimEventCues>(registry)?;
    register_component::<PlayCue>(registry)?;
    register_component::<StopCue>(registry)?;
    register_component::<SetCuePitch>(registry)?;
    register_component::<SetBusGain>(registry)?;
    register_component::<SetBusMute>(registry)?;
    register_component::<crate::effect::SetBusEffect>(registry)?;
    register_component::<AudioPlayback>(registry)?;
    register_component::<AudioFinished>(registry)?;
    registry.register::<crate::Cue>()?;
    registry.register::<crate::BusLayout>()?;
    Ok(())
}
