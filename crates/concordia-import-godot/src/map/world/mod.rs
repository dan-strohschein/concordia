//! World systems (M5 5.6): navigation, UI, audio, particles, the environment and data
//! resources, mapped onto interchange 1.3.

mod audio;
mod bbcode;
mod curve;
mod data;
mod environment;
pub(crate) mod gradient_texture;
mod nav;
mod noise_texture;
mod nova;
mod particles;
mod post;
pub(crate) use post::no_environment;
pub(crate) mod referenced;
pub(crate) mod res;
mod script_refs;
pub(crate) mod script_shaders;
pub(crate) mod set_uniforms;
mod style;
mod sub_emitter;
mod text_files;
mod theme;
mod ui;
mod ui_widgets;

use std::sync::Arc;

pub(crate) use nova::resources as nova_resources;

use super::project_mapper::ProjectMapper;
use super::registry::NodeMapper;

/// The node mappers 5.6 registers.
pub(crate) fn node_mappers() -> Vec<Arc<dyn NodeMapper>> {
    vec![
        Arc::new(nav::NavRegion),
        Arc::new(nav::NavObstacle),
        Arc::new(nav::NavAgentMapper),
        Arc::new(ui::Control),
        Arc::new(ui::Label),
        Arc::new(ui::RichTextLabel),
        Arc::new(ui::Button),
        Arc::new(ui::TextureRect),
        Arc::new(ui::ColorRect),
        Arc::new(ui::ProgressBar),
        Arc::new(ui::Container),
        Arc::new(ui_widgets::TextureProgressBar),
        Arc::new(ui_widgets::TextureButton),
        Arc::new(ui_widgets::NinePatchRect),
        Arc::new(ui_widgets::ScrollContainer),
        Arc::new(ui_widgets::TabContainer),
        Arc::new(ui_widgets::OptionButton),
        Arc::new(ui_widgets::SpinBox),
        Arc::new(ui_widgets::Sprite2dInUi),
        Arc::new(audio::StreamPlayer),
        Arc::new(particles::Particles),
        Arc::new(particles::ParticleCollider),
        Arc::new(nova::NovaSystem),
        Arc::new(environment::WorldEnvironment),
    ]
}

/// The project mappers 5.6 registers.
pub(crate) fn project_mappers() -> Vec<Arc<dyn ProjectMapper>> {
    vec![
        Arc::new(audio::BusLayout),
        Arc::new(audio::AudioFiles),
        Arc::new(theme::Themes),
        Arc::new(data::DataResources),
        Arc::new(noise_texture::NoiseTextures),
        Arc::new(text_files::TextFiles),
        Arc::new(referenced::ReferencedAssets),
    ]
}
