//! concordia-import-godot integration tests for world systems (M5 5.6): navigation, UI, audio,
//! particles, the environment and data resources. Every fixture is written by the tests, and
//! every mapped output is loaded back through its engine loader.

mod audio;
mod canvas_material;
mod choice_widgets;
mod data;
mod engine;
mod environment;
mod nav;
mod noise;
mod nova;
mod particles;
mod post;
mod quick_wins;
mod referenced;
mod registry;
#[path = "../godot_map/support.rs"]
mod support;
mod ui;
mod ui_fidelity;
mod ui_leftovers;
mod vorbis;
