//! M21 21.105 (ADR-0540): `ui.interact` lays out with assets named during play. Godot measures a
//! `Label` with the font its theme override names whenever that is set (`add_theme_font_override`
//! at run time included); Unreal's `UTextBlock::SetFont` re-measures the widget's desired size.
//!
//! A one-line label "MMMMMMMMMM" pinned at (10, 10) with `pointer: Stop` grows to its text
//! (ADR-0532). Its font, the project's imported Noto Sans Mono, is set in the play world after
//! play starts, so the play-start snapshot doesn't hold it. Noto Sans Mono's `M` advances
//! `advance_m / units_per_em · 16` px (600 / 1000 · 16 = 9.6), so the label spans x 10..106 and a
//! pointer at x 100 is over it, at x 130 not. Before 21.105 the simulation measured it with the
//! fallback font (Noto Sans, M = 14.7 px: 10..157), so x 130 was consumed too.

mod common;

use common::play::{Play, at};
use common::{font_bytes, metrics};
use concordia_input::ConsumedActions;
use serde_json::json;

const TEXT: &str = "MMMMMMMMMM";

/// Whether the pointer at each x (y 20) was consumed, with the world hashes, at `threads`.
fn probe(threads: usize, xs: &[f32]) -> (Vec<bool>, Vec<String>) {
    let mut play = Play::new(threads);
    let dir = play.project().join("fonts");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("mono.ttf"), font_bytes("NotoSansMono-Regular.ttf")).unwrap();
    // A fixed id, so runs at 1 and 8 threads hash the same reference.
    std::fs::write(
        dir.join("mono.ttf.import.ron"),
        r#"Sidecar(id: "018bcfe5-6800-7000-a424-6c55076b1305", importer: "font", importer_version: 1, settings: {}, sub_assets: {})"#,
    )
    .unwrap();
    let id = play.ok("asset.import", json!({"path": "fonts/mono.ttf"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let root = play.root();
    let label = play.pinned(
        &root,
        [10.0, 10.0, 20.0, 20.0],
        json!({
            "UiNode": {"pointer": "Stop", "position": {"Anchored": {"offsets": {"left": 10.0, "top": 10.0, "right": 20.0, "bottom": 20.0}}}},
            "UiText": {"runs": [{"text": TEXT}], "wrap": "None"},
        }),
    );
    play.tick(vec![]);
    play.ok(
        "component.set",
        json!({"entity": label, "component": "UiStyle", "value": {"font": format!("asset:{id}")}, "world": "play"}),
    );
    let mut hashes = Vec::new();
    let consumed = xs
        .iter()
        .map(|&x| {
            hashes.push(play.tick(vec![at(x, 20.0)]));
            play.resource::<ConsumedActions>()
                .unwrap()
                .pointer_consumed()
        })
        .collect();
    (consumed, hashes)
}

#[test]
fn a_label_in_a_run_time_font_hit_tests_at_the_fonts_width() {
    let m = metrics(&font_bytes("NotoSansMono-Regular.ttf"));
    let right = 10.0 + TEXT.len() as f32 * m.mono_advance(16.0);
    assert!(
        (right - 106.0).abs() < 0.5,
        "Noto Sans Mono's 10 M end at {right}"
    );
    let xs = [100.0, 130.0, 160.0];
    let (one, hashes_one) = probe(1, &xs);
    assert_eq!(one, [true, false, false], "consumed at x {xs:?}");
    let (eight, hashes_eight) = probe(8, &xs);
    assert_eq!(eight, one, "8 threads lay out as 1");
    assert_eq!(hashes_eight, hashes_one, "and hash the same");
}
