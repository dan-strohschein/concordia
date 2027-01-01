# Concordia task runner. `just` lists recipes.
set shell := ["bash", "-euo", "pipefail", "-c"]

guest := "tests/fixtures/wasm/hello-guest/Cargo.toml"
wasm_dir := "target/wasm-fixtures"
native_dir := "target/native-fixtures"
dll_ext := if os() == "macos" { "dylib" } else if os() == "windows" { "dll" } else { "so" }
dll_prefix := if os() == "windows" { "" } else { "lib" }

# List recipes
default:
    @just --list

# Audit the toolchain
doctor:
    tools/doctor.sh

# Format all code
fmt:
    cargo fmt --all
    cargo fmt --manifest-path {{guest}}

# Check formatting
fmt-check:
    cargo fmt --all --check
    cargo fmt --manifest-path {{guest}} --check

# rustfmt check + clippy (warnings are errors)
lint: fmt-check
    cargo clippy --workspace --all-targets --all-features -- -D warnings
    cargo clippy --manifest-path {{guest}} --target wasm32-wasip2 -- -D warnings
    cargo clippy -p concordia-script-guest -p conformance-guest -p nav-guest -p audio-guest -p input-guest -p reach-guest -p play-guest -p puppet-guest -p spawn-guest -p effects-guest -p runtime-guest -p wanderers -p lamplight-rules -p test-room-rules -p arena-rules -p coop-rules -p hello-wasm -p evolve-probe-guest -p evolve-impostor-guest --target wasm32-wasip2 -- -D warnings

# Download every crate the tests build or inspect with `--offline`, for all platforms
fetch:
    cargo fetch --locked
    cargo fetch --locked --manifest-path tests/fixtures/m3-studio-game/scripts/player_controller/Cargo.toml

# Build and validate WASM guest fixtures
wasm:
    cargo build --manifest-path {{guest}} --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/hello_guest.wasm
    # The script conformance module, then its v2 build (for reload tests).
    cargo build -p conformance-guest --features v2 --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    cp {{wasm_dir}}/wasm32-wasip2/release/conformance_guest.wasm {{wasm_dir}}/wasm32-wasip2/release/conformance_guest_v2.wasm
    cargo build -p conformance-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/conformance_guest.wasm
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/conformance_guest_v2.wasm
    # The nav guest (engine signals and components by name, 2.5b.1).
    cargo build -p nav-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/nav_guest.wasm
    # The audio guest (raises the engine's PlayCue, 2.7a.2).
    cargo build -p audio-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/audio_guest.wasm
    # The input guest (reads InputActions, 2.10a).
    cargo build -p input-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/input_guest.wasm
    # The procgen guest (meshes, material instances and lights made at run time, M21 21.9).
    cargo build -p procgen-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/procgen_guest.wasm
    # The save guest (save slots and settings through the save imports, M21 21.26).
    cargo build -p save-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/save_guest.wasm
    # The engine guest (clocks, time dilation, log severity, applied settings, input-map edits, M21 21.33).
    cargo build -p engine-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/engine_guest.wasm
    # The reach guest (widget trees, navigation, the date, field of view, impulses, M21 21.37).
    cargo build -p reach-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/reach_guest.wasm
    # The puppet guest (animation, bone attachments, overlays, mesh reads by Godot path, M21 21.39).
    cargo build -p puppet-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/puppet_guest.wasm
    # The spawn guest (prefab spawns by res:// path, static collision from scripts, M21 21.41).
    cargo build -p spawn-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/spawn_guest.wasm
    # The content guest (asset registry listings, text assets, sub-resource classes, M21 21.36).
    cargo build -p content-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/content_guest.wasm
    # The play guest (overlap events, spawn ids in the same run, sounds, M21 21.38).
    cargo build -p play-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/play_guest.wasm
    # The effects guest (named material parameters, texture arrays, particle effects, M21 21.40).
    cargo build -p effects-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/effects_guest.wasm
    # The runtime guest (teleports and widgets' laid-out geometry, M21 21.43).
    cargo build -p runtime-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/runtime_guest.wasm
    # The sample module (examples/m2-scripting).
    cargo build -p wanderers --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/wanderers.wasm
    mkdir -p examples/m2-scripting/build
    cp {{wasm_dir}}/wasm32-wasip2/release/wanderers.wasm examples/m2-scripting/build/wanderers.wasm
    # The M11 sample's shard timer (examples/m11-sparx, 11.13).
    cargo build -p shard-timer --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/shard_timer.wasm
    mkdir -p examples/m11-sparx/build
    cp {{wasm_dir}}/wasm32-wasip2/release/shard_timer.wasm examples/m11-sparx/build/shard_timer.wasm
    # The M23 test room's rules (examples/m23-test-room, 23a.7).
    cargo build -p test-room-rules --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/test_room_rules.wasm
    mkdir -p examples/m23-test-room/build
    cp {{wasm_dir}}/wasm32-wasip2/release/test_room_rules.wasm examples/m23-test-room/build/test_room_rules.wasm
    # The M23 arena's rules (examples/m23-arena, 23c.1).
    cargo build -p arena-rules --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/arena_rules.wasm
    mkdir -p examples/m23-arena/build
    cp {{wasm_dir}}/wasm32-wasip2/release/arena_rules.wasm examples/m23-arena/build/arena_rules.wasm
    # The M22 co-op sample's rules (examples/m22-coop, 22.3e).
    cargo build -p coop-rules --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/coop_rules.wasm
    mkdir -p examples/m22-coop/build
    cp {{wasm_dir}}/wasm32-wasip2/release/coop_rules.wasm examples/m22-coop/build/coop_rules.wasm
    # Lamplight's rules module (examples/m2-lamplight, 2.10c).
    cargo build -p lamplight-rules --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/lamplight_rules.wasm
    # Evolve's sample WASM plugin (examples/plugins/hello-wasm, M6 6.4), the host's probe plugin, and an impostor it must refuse.
    # Its v2 build first (adds `hello-wasm.wave`, for reload tests), then the real one.
    cargo build -p hello-wasm --features v2 --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    cp {{wasm_dir}}/wasm32-wasip2/release/hello_wasm.wasm {{wasm_dir}}/wasm32-wasip2/release/hello_wasm_v2.wasm
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/hello_wasm_v2.wasm
    cargo build -p hello-wasm -p evolve-probe-guest -p evolve-impostor-guest --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/hello_wasm.wasm
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/evolve_probe_guest.wasm
    wasm-tools validate {{wasm_dir}}/wasm32-wasip2/release/evolve_impostor_guest.wasm
    mkdir -p examples/plugins/hello-wasm/build
    cp {{wasm_dir}}/wasm32-wasip2/release/hello_wasm.wasm examples/plugins/hello-wasm/build/hello_wasm.wasm

# Build Lamplight's two modules into examples/m2-lamplight/build (after `just wasm` and
# `just native-fixtures`), where its concordia.toml loads them
lamplight-build: wasm native-fixtures
    mkdir -p examples/m2-lamplight/build
    cp {{wasm_dir}}/wasm32-wasip2/release/lamplight_rules.wasm examples/m2-lamplight/build/lamplight_rules.wasm
    cp {{native_dir}}/out/lamplight_fog.{{dll_ext}} examples/m2-lamplight/build/lamplight_fog.{{dll_ext}}

# Build the players `concordia package` ships (stock, and `--dev`'s) into target/release, where it
# looks for them
players:
    cargo build --release -p concordia-player --bin concordia-player
    cargo build --release -p concordia-player --features dev --bin concordia-player-dev

# Build Evolve's example native plugin (M6 6.3) into examples/plugins/hello-native/build/, where its
# evolve.toml's module path points (approve it with `concordia plugin approve concordia.hello-native`)
hello-native-build: native-fixtures
    mkdir -p examples/plugins/hello-native/build
    cp {{native_dir}}/out/hello_native.{{dll_ext}} examples/plugins/hello-native/build/hello_native.{{dll_ext}}

# Play Lamplight, the M2 sample, in a window (builds its modules first; release for smooth play)
# Rebuild the M4 canyon (examples/m4-canyon, 4.4c): its generated meshes and their sidecars, the
# scene and the two perf scenes, from `concordia_gen::canyon::Canyon::M4`.
canyon-build:
    cargo run -p concordia-tests --bin canyon_build

# Rebuild the M8 quarry (examples/m8-quarry, 8.11b): its generated meshes (the ground, the wall,
# the projectile, the cape and skirt panels) and their sidecars, the wall's recipe, the launcher's
# graph, the garments, the body proxies and the scene.
quarry-build:
    cargo run -p concordia-tests --bin quarry_build

# Rebuilds examples/m4-lighting's scenes (M4 4.7): meshes by gen.run, the layout, the sun.
lighting-build:
    cargo run -p concordia-tests --bin lighting_build

# Rebuilds examples/m7-crowd (M7 7.9): the square, its crowd of 100,000 and the walker.
crowd-build:
    cargo run -p concordia-tests --bin crowd_build

# Rebuilds examples/m9-photon's gate scenes (M9 9.0b6): closed rooms of built-in meshes.
photon-build:
    cargo run -p concordia-tests --bin photon_build

# Rebuilds examples/m10-shadows' gate scenes (M10 10.0): the lantern hall, the spell arena, the
# glass hall and the rubble, their materials and generated meshes' sidecars.
shadows-build:
    cargo run -p concordia-tests --bin shadows_build

# Rebuilds examples/m11-sparx's gate content (M11 11.0/11.13): the flipbook, generated texture and
# mesh, materials, the seven effects and the seven scenes.
sparx-build: wasm
    cargo run -p concordia-tests --bin sparx_build

# Writes only examples/m11-sparx's flipbook texture, which git leaves out and `gen.restore` can't remake
sparx-flipbook:
    cargo run -q -p concordia-tests --bin sparx_build -- --flipbook

# Rebuilds examples/m12-rig's gate content (M12 12.0a): the four characters (.glb) and the five
# scenes.
rig-build:
    cargo run -p concordia-tests --bin rig_build

# Regenerates the Godot oracle's measured poses (M13 13.0) in tests/fixtures/anim/oracle: every
# case, or one (`just godot-oracle blend2_amount_ramp`). Needs Godot 4.7 (GODOT_BIN, default
# target/toolchain/godot/4.7/godot); CI never runs it and only reads the committed JSON.
godot-oracle case="":
    tools/godot-oracle/run.sh {{case}}

# Writes crates/concordia-script-guest/tests/fixtures/godot_noise.json (needs Godot 4.7).
# Regenerates the FastNoiseLite and Image parity fixture (M21 21.29) from Godot itself.
godot-noise-oracle:
    "${GODOT_BIN:-target/toolchain/godot/4.7/godot}" --headless -s tools/godot-oracle/noise_oracle.gd \
        -- --out "$PWD/crates/concordia-script-guest/tests/fixtures/godot_noise.json"

# Regenerates the Godot sample (M5 5.3, examples/godot-sample) with make_sample.py, lets Godot
# import it, captures its oracle (tests/fixtures/godot/oracle: scene_bounds, probe, trace and
# anim_tree) and records both in tests/fixtures/fixtures.lock.ron. Needs Godot 4.7 like godot-oracle.
godot-sample:
    #!/usr/bin/env bash
    set -euo pipefail
    godot="${GODOT_BIN:-target/toolchain/godot/4.7/godot}"
    python3 -I tools/fixtures/godot/make_sample.py
    tools/godot-oracle/run.sh sample
    cargo run -q -p concordia-tests --bin godot_sample_build -- lock \
        --editor "Godot $("$godot" --version | tail -n 1)" --date "$(date -u +%F)"

# Regenerates the synthetic Unreal bundle (M5 5.10, D11: tests/fixtures/unreal/sample.ixbundle)
# with make_bundle.py, which uses the exporter plugin's own writer, and records it in
# tests/fixtures/fixtures.lock.ron. No Unreal editor needed.
unreal-bundle:
    python3 -I -B tools/fixtures/unreal/make_bundle.py
    cargo run -q -p concordia-tests --bin unreal_bundle_build -- lock --date "$(date -u +%F)"

# The guest mirror drift checks (M21 21.83, ADR-0510): no engine, GPU or WASM build; CI runs them.
mirrors:
    cargo test -p concordia-mirror-tests

# The Python tool tests (M5 5.10): the Unreal exporter's pytest suite against a stub `unreal`
# module. Needs pytest (CI pins it; locally `python3 -m pip install pytest` in a venv).
test-tools:
    python3 -B -m pytest -q -p no:cacheprovider tools/unreal-exporter/tests

# Exports levels from an Unreal project with the exporter's commandlet (M5 5.10; local only).
# Needs UE_EDITOR (UnrealEditor-Cmd) and tools/unreal-exporter/ConcordiaExporter copied into the
# project's Plugins/. Example: just unreal-export ~/P/P.uproject /Game/Courtyard target/P.ixbundle
unreal-export project levels out:
    "${UE_EDITOR:?set UE_EDITOR to UnrealEditor-Cmd}" "{{project}}" -run=ConcordiaExport \
        -Levels="{{levels}}" -Out="$(python3 -I -c 'import os,sys; print(os.path.abspath(sys.argv[1]))' '{{out}}')" -unattended -nosplash -stdout

# Builds the Unreal sample (M5 5.12, examples/unreal-sample) and exports it with its trace:
# concordia-gen's assets, build_sample.py through the editor's Python commandlet, the exporter's
# commandlet (unreal-export), then BP_Door's play-in-editor trace at a fixed 60 Hz added to the
# bundle. Local only (D11; CI imports the synthetic bundle). Needs UE_EDITOR (UnrealEditor-Cmd,
# UE 5.4+) and BP_Door and the landscape made once by hand (examples/unreal-sample/README.md).
export-fixtures engine out="target/unreal-sample.ixbundle":
    #!/usr/bin/env bash
    set -euo pipefail
    if [ "{{engine}}" != unreal ]; then
        echo "export-fixtures: only 'unreal' is exported here, not '{{engine}}' (Godot: just godot-sample)" >&2
        exit 2
    fi
    editor="${UE_EDITOR:?set UE_EDITOR to UnrealEditor-Cmd (Unreal Engine 5.4+)}"
    root="$(pwd)"
    project="$root/examples/unreal-sample/ConcordiaUnrealSample.uproject"
    plugin="$root/examples/unreal-sample/Plugins/ConcordiaExporter"
    rm -rf "$plugin" && mkdir -p "$(dirname "$plugin")"
    cp -R tools/unreal-exporter/ConcordiaExporter "$plugin"
    assets="$root/target/unreal-sample-assets"
    rm -rf "$assets" && mkdir -p "$assets"
    cargo run -q -p concordia-tests --bin unreal_bundle_build -- assets "$assets" > /dev/null
    script="$plugin/Content/Python/concordia_exporter/build_sample.py"
    "$editor" "$project" -run=pythonscript -script="$script build $assets" -unattended -nosplash -stdout
    just unreal-export "$project" /Game/Courtyard "{{out}}"
    out="$(python3 -I -c 'import os,sys; print(os.path.abspath(sys.argv[1]))' '{{out}}')"
    "$editor" "$project" -ExecutePythonScript="$script trace $out" -UseFixedTimeStep -FPS=60 \
        -unattended -nosplash -stdout
    if [ ! -f "$out/oracle/BP_Door.trace.json" ]; then
        echo "export-fixtures: the trace was not recorded into $out (see the editor's log)" >&2
        exit 1
    fi
    echo "export-fixtures: wrote $out"

# Parses every tscn, tres, project.godot, .import and .uid file of the private reference port
# (M5 5.2). Needs CONCORDIA_PORT_SRC; fails, never skips, without it.
corpus:
    cargo nextest run -p concordia-import-godot --run-ignored ignored-only -E 'test(corpus_parses_every_tscn_tres_and_project_godot)'

play-sample: lamplight-build
    cargo run --release -p concordia-cli -- run --project examples/m2-lamplight

# Build only the M23 test room's rules module into examples/m23-test-room/build
test-room-build:
    cargo build -p test-room-rules --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    mkdir -p examples/m23-test-room/build
    cp {{wasm_dir}}/wasm32-wasip2/release/test_room_rules.wasm examples/m23-test-room/build/test_room_rules.wasm

# Walk around the M23 test room (examples/m23-test-room) with the AI's drawings on (F3 hides them)
test-room: test-room-build
    cargo run --release -p concordia-cli -- run --project examples/m23-test-room --debug-layers ai_senses,ai_memory,ai_turns,ai_places

# Build only the M23 arena's rules module into examples/m23-arena/build
arena-build:
    cargo build -p arena-rules --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    mkdir -p examples/m23-arena/build
    cp {{wasm_dir}}/wasm32-wasip2/release/arena_rules.wasm examples/m23-arena/build/arena_rules.wasm

# Play the M23 test arena (examples/m23-arena); add `ai_turns,ai_senses` to see the AI's drawings (F3 hides them)
arena layers="": arena-build
    cargo run --release -p concordia-cli -- run --project examples/m23-arena {{ if layers == "" { "" } else { "--debug-layers " + layers } }}

# Build only the co-op sample's rules module into examples/m22-coop/build
coop-build:
    cargo build -p coop-rules --target wasm32-wasip2 --release --target-dir {{wasm_dir}}
    mkdir -p examples/m22-coop/build
    cp {{wasm_dir}}/wasm32-wasip2/release/coop_rules.wasm examples/m22-coop/build/coop_rules.wasm

# Play the co-op sample (examples/m22-coop): a server and N client windows with simulated lag. `just coop 2 75 10 0.01` is 75 ms one way (150 round trip), 10 ms jitter, 1% loss; closing every window or Ctrl-C stops it all
coop clients="2" latency_ms="0" jitter_ms="0" loss="0": coop-build
    cargo build --release -p concordia-cli
    examples/m22-coop/play.sh {{clients}} {{latency_ms}} {{jitter_ms}} {{loss}}

# Build native module library fixtures (ADR-0061), in their own target dir so their features
# never unify into the workspace build
native-fixtures:
    mkdir -p {{native_dir}}/out
    cargo build -p conformance-guest --features dylib,v2 --target-dir {{native_dir}}
    cp {{native_dir}}/debug/{{dll_prefix}}conformance_guest.{{dll_ext}} {{native_dir}}/out/conformance_guest_v2.{{dll_ext}}
    cargo build -p conformance-guest --features dylib,layout2 --target-dir {{native_dir}}
    cp {{native_dir}}/debug/{{dll_prefix}}conformance_guest.{{dll_ext}} {{native_dir}}/out/conformance_guest_layout2.{{dll_ext}}
    cargo build -p conformance-guest --features dylib --target-dir {{native_dir}}
    cp {{native_dir}}/debug/{{dll_prefix}}conformance_guest.{{dll_ext}} {{native_dir}}/out/conformance_guest.{{dll_ext}}
    cargo build -p wanderers --features dylib --target-dir {{native_dir}}
    cp {{native_dir}}/debug/{{dll_prefix}}wanderers.{{dll_ext}} {{native_dir}}/out/wanderers.{{dll_ext}}
    cargo build -p input-guest --features dylib --target-dir {{native_dir}}
    cp {{native_dir}}/debug/{{dll_prefix}}input_guest.{{dll_ext}} {{native_dir}}/out/input_guest.{{dll_ext}}
    cargo build -p lamplight-fog --features dylib --target-dir {{native_dir}}
    cp {{native_dir}}/debug/{{dll_prefix}}lamplight_fog.{{dll_ext}} {{native_dir}}/out/lamplight_fog.{{dll_ext}}
    cargo build -p grove-port --features dylib --target-dir {{native_dir}}
    cp {{native_dir}}/debug/{{dll_prefix}}grove_port.{{dll_ext}} {{native_dir}}/out/grove_port.{{dll_ext}}
    cargo build -p bad-abi-guest --target-dir {{native_dir}}
    cp {{native_dir}}/debug/{{dll_prefix}}bad_abi_guest.{{dll_ext}} {{native_dir}}/out/bad_abi_guest.{{dll_ext}}
    cargo build -p conformance-guest --features abi_v2 --target-dir {{native_dir}}
    cp {{native_dir}}/debug/{{dll_prefix}}conformance_guest.{{dll_ext}} {{native_dir}}/out/conformance_guest_abi2.{{dll_ext}}
    cargo build -p hello-native --features dylib,v2 --target-dir {{native_dir}}
    cp {{native_dir}}/debug/{{dll_prefix}}hello_native.{{dll_ext}} {{native_dir}}/out/hello_native_v2.{{dll_ext}}
    cargo build -p hello-native --features dylib --target-dir {{native_dir}}
    cp {{native_dir}}/debug/{{dll_prefix}}hello_native.{{dll_ext}} {{native_dir}}/out/hello_native.{{dll_ext}}
    cargo build -p fault-plugin --features dylib,describe_panic --target-dir {{native_dir}}
    cp {{native_dir}}/debug/{{dll_prefix}}fault_plugin.{{dll_ext}} {{native_dir}}/out/fault_plugin_describe_panic.{{dll_ext}}
    cargo build -p fault-plugin --features dylib,marker_text --target-dir {{native_dir}}
    cp {{native_dir}}/debug/{{dll_prefix}}fault_plugin.{{dll_ext}} {{native_dir}}/out/fault_plugin_marker_text.{{dll_ext}}
    cargo build -p fault-plugin --features dylib --target-dir {{native_dir}}
    cp {{native_dir}}/debug/{{dll_prefix}}fault_plugin.{{dll_ext}} {{native_dir}}/out/fault_plugin.{{dll_ext}}

# The native guests the M6 6.3 tests load (`concordia-script-abi`/`-native` V2, `concordia-evolve`'s
# native host), built from the current sources into `out`; run the tests with
# CONCORDIA_NATIVE_FIXTURES_DIR=<out>. For mutation runs of guest-side code: the shared fixtures
# stay untouched.
evolve-native-fixtures out:
    #!/usr/bin/env bash
    set -euo pipefail
    out="$(realpath -m '{{out}}')"; target="$out/build"; mkdir -p "$out"
    build() {
        cargo build -q -p "$1" --features "$2" --target-dir "$target"
        cp "$target/debug/{{dll_prefix}}$3.{{dll_ext}}" "$out/$4.{{dll_ext}}"
    }
    build conformance-guest dylib conformance_guest conformance_guest
    build conformance-guest abi_v2 conformance_guest conformance_guest_abi2
    build hello-native dylib,v2 hello_native hello_native_v2
    build hello-native dylib hello_native hello_native
    build fault-plugin dylib,describe_panic fault_plugin fault_plugin_describe_panic
    build fault-plugin dylib,marker_text fault_plugin fault_plugin_marker_text
    build fault-plugin dylib fault_plugin fault_plugin

# All tests and doc tests
test: wasm native-fixtures
    cargo nextest run --workspace --no-tests=fail
    cargo test --doc --workspace

# License and supply-chain checks
deny:
    cargo deny check
    cargo deny --manifest-path {{guest}} check licenses bans sources
    cargo deny --manifest-path tests/fixtures/m3-studio-game/scripts/player_controller/Cargo.toml check licenses bans sources

# Full CI, then the milestone's gate tests (tests/gates/<prefix>_*.rs, in concordia-tests' one
# `integration` binary, named `<prefix>_<file>::<test>`)
gate milestone: ci
    just gate-tests {{milestone}}

# Only the milestone's gate tests (CI runs these after its own lint/test/deny steps).
# Always --no-fail-fast, so a known failure (a Mac-only golden) can't hide the full count.
# --workspace keeps feature unification identical to `just test`, so nothing recompiles.
# Some gate items are crate tests, added by name pattern per milestone (M9: the furnace and leak
# tests of card lighting, the final gather and the probes, the fog hall, and the default project's
# GI; P8. M11: the GPU simulation's and interface bindings' tests, 11.6b and 11.10b, and 11.8's
# sorting, shadow, fog and bounce-light tests behind the glass-and-fog item. M13: 13.1's version 1
# baseline poses, gate item 1. M5: 5.0's view goldens and triplanar tests, item 1; 5.11's bounds
# against the bundle oracle, item 5; 5.13's report snapshots and verdict-free schema, item 6.
# M16: each effect's CPU-reference, off-is-bit-for-bit, energy, flicker and convergence tests
# and the post defaults, items 1-5; `concordia new`'s defaults, item 6; 16.7c's importer
# mappings, item 7; M9's quality, fallback and fog-hall gates on their pinned scenes, item 8).
# M18 is editor-only: its gate is `just editor-gate` (the editor suite and tests/e2e/m18.spec.ts).
# M15: the unwrapper's determinism (1, 2 and 8 threads; its pinned Linux hashes), R4's bars and
# chart counts over the corpus, and 15.2b's byte-identity pins and thread-count check at import
# (items 1 and 5).
# M6: 6.4's capability, fs-scope and net refusals and its WASM systems' 1/8-thread determinism
# (items 3 and 6); 6.3's approval, tamper and library-hash refusals and its native systems' 1/8-thread
# hashes (items 6 and 8); 6.5a's opaque round trip (item 5); 6.6b's reproducible package. Needs `just wasm` and `just native-fixtures`.
# M22: the real server binary, the play-test tools, and the editor's play-test (its e2e spec, item 8;
# needs `pnpm install` in editor/ui and the `concordia` binary).
# M19: the package's and the player's own tests (packaged Lamplight against `concordia run`; items 1-6).
# M23b is editor-only too: `just behavior-gate` (the behavior editor's specs and tests/e2e/m23b.spec.ts).
# Every `tests/gates/<prefix>_*.rs` module in the integration binary is picked up by its name, so
# a new gate file (M5's `m5_godot_playable`, 5.8) needs only its `mod` line in `integration/main.rs`.
gate-tests milestone:
    prefix=$(echo "{{milestone}}" | tr '[:upper:]' '[:lower:]' | sed 's/-/_minus/'); \
    if [ "$prefix" = "m18" ]; then just editor-gate; exit $?; fi; \
    if [ "$prefix" = "m23b" ]; then just behavior-gate; exit $?; fi; \
    if ! ls tests/gates/${prefix}_*.rs >/dev/null 2>&1; then \
        echo "No gate tests for {{milestone}} yet (expected tests/gates/${prefix}_*.rs); they are written when the milestone's gate is built." >&2; \
        exit 1; \
    fi; \
    case "$prefix" in \
        m9) extra=" | (package(concordia-render) & test(/furnace|leak|fog_hall/)) | (package(concordia-app) & test(/::a_new_project_runs_photon_where_the_caps_allow_and_probes_elsewhere$/)) | (package(concordia-cli) & test(/^new_project_template_names_the_defaults$/))" ;; \
        m11) extra=" | (package(concordia-render) & (test(/^sparx::(tests|bind_tests)::/) | test(/^(particles_sort_with_translucent_surfaces|lit_smoke_darkens_in_shadow|fog_applies_to_particles)$/))) | (binary_id(concordia-tests::integration) & test(/^volume_light::(lit_sprite_receives_bounce_light_from_the_volume|unlit_and_additive_emitters_ignore_the_volume)$/))" ;; \
        m5) extra=" | (package(concordia-render) & binary(uv_sets) & test(/^(uv_and_texel_density_view_modes_render|triplanar_projection_has_no_seams_on_a_rotated_cube|triplanar_normal_maps_light_correctly)$/)) | (package(concordia-import-unreal) & binary(unreal_import) & test(/^(bundle::imported_actor_world_bounds_match_unreal_oracle|landscape::landscape_heightmap_imported_as_terrain_matching_oracle_bounds|license::license_report_matches_snapshot)$/)) | (package(concordia-import-godot) & binary(godot_map) & test(/^license::license_report_matches_snapshot$/)) | (package(concordia-interchange) & binary(license) & test(/^license_report_schema_has_no_verdict_fields$/))" ;; \
        m16) extra=" | (package(concordia-render-types) & (binary(bloom) | binary(exposure) | binary(grading) | binary(dof) | binary(motion_blur) | binary(lens) | binary(post_defaults))) | (package(concordia-assets) & binary(lut)) | (package(concordia-render) & (binary(bloom) | binary(auto_exposure) | binary(grading) | binary(dof) | binary(motion_blur) | binary(lens) | binary(view_modes) | (kind(lib) & test(/^(bloom|exposure|readback|grade|post|post_stats|view_mode)::|lut_gpu_sample/)))) | (package(concordia-import-godot) & binary(godot_world) & test(/^post::/)) | (package(concordia-import-unreal) & binary(unreal_import) & test(/^post::/)) | (package(concordia-cli) & binary(cli_new) & test(/^new_project_(template_names_the_defaults|renders_with_bloom_and_auto_exposure)$/)) | (package(concordia-mcp) & test(/^tech_artist_can_tune_post_over_mcp$/)) | (binary_id(concordia-tests::integration) & test(/^m9_(quality|fallbacks|fog_hall)::/))" ;; \
        m15) extra=" | (package(concordia-unwrap) & ((binary(unwrap) & test(/^(unwrap_is_identical_across_thread_counts|unwrap_output_hash_is_pinned)$/)) | binary(bars) | (binary(packing) & test(/^packing_is_identical_across_thread_counts$/)) | (binary(charts) & test(/^chart_counts_are_within_one_and_a_half_xatlas$/)))) | (package(concordia-import-gltf) & binary(uvs) & test(/^(default_settings_keep_artifacts_byte_identical|generated_uvs_are_identical_across_thread_counts)$/)) | (package(concordia-import-fbx) & binary(uvs) & test(/^default_settings_keep_artifacts_byte_identical$/))" ;; \
        m6) extra=" | (package(concordia-script-wasm) & binary(plugin) & test(/^(ungranted_capability_is_denied_with_the_grant_to_add|scoped_grant_allows_only_matching_methods|filesystem_access_is_limited_to_granted_dirs|hand_edited_fs_grants_outside_the_project_are_refused_at_load|net_grant_is_refused_in_m6|wasm_plugin_systems_are_deterministic_across_threads)$/)) | (package(concordia-evolve) & binary(native_host) & test(/^(unapproved_native_plugin_is_not_loaded|tampered_plugin_is_refused_until_reapproved|tampering_with_the_library_alone_is_refused|lock_with_matching_hash_but_no_approval_is_refused|bytes_loaded_are_the_bytes_approved|plugin_systems_hash_identically_at_1_and_8_threads)$/)) | (package(concordia-scene) & binary(opaque) & test(/^scene_with_missing_plugin_components_roundtrips_byte_identical$/)) | (package(concordia-cli) & binary(plugin_cli) & test(/^plugin_package_is_reproducible$/)) | (package(concordia-evolve) & binary(process) & test(/^(unapproved_process_module_is_not_run|changed_process_executable_needs_reapproval)$/))" ;; \
        m13) extra=" | (package(concordia-anim) & binary(graph_v1_baseline) & test(/^v1_graphs_keep_their_sampled_poses$/))" ;; \
        m23a) extra=" | (package(concordia-app) & test(/::a_project_without_ai_adds_no_ai_work$/))" ;; \
        m19) extra=" | package(concordia-player) | package(concordia-package)" ;; \
        m22) extra=" | (binary_id(concordia-tests::integration) & test(/^(server|playtest)::/))" ;; \
        *) extra="" ;; \
    esac; \
    cargo nextest run --workspace --no-tests=fail --no-fail-fast -E "(binary_id(concordia-tests::integration) & test(/^${prefix}_/))${extra}" || exit $?; \
    if [ "$prefix" = "m22" ]; then cd editor/ui && pnpm exec vite build && pnpm exec playwright test tests/e2e/playtest.spec.ts; fi

# Live-agent gate: a real Claude Code session on your subscription (no API key), outcomes asserted
gate-live milestone:
    prefix=$(echo "{{milestone}}" | tr '[:upper:]' '[:lower:]' | sed 's/-/_minus/'); \
    tools/gates/${prefix}_live.sh

# Private port gate (M5 5.9, D14): the milestone's checks on the reference port, read through
# CONCORDIA_PORT_SRC (its Godot project) and CONCORDIA_PORT_PROJECT (the port project, whose
# port/gate.ron holds the expectations). Runs tests/gates/port_<prefix>.rs's ignored gate test;
# fails, never skips, without the port. Not part of `just gate-tests`.
gate-port milestone:
    #!/usr/bin/env bash
    set -euo pipefail
    prefix=$(echo "{{milestone}}" | tr '[:upper:]' '[:lower:]' | sed 's/-/_minus/')
    if [ ! -f "tests/gates/port_${prefix}.rs" ]; then
        echo "No private port gate for {{milestone}} (expected tests/gates/port_${prefix}.rs)." >&2
        exit 1
    fi
    if [ -n "${CONCORDIA_BLESS:-}" ]; then
        echo "CONCORDIA_BLESS is set: the gate would write the port's goldens instead of comparing them. Unset it to run the gate (bless on purpose as docs/guides/porting-from-godot.md, \"The private port gate\", says)." >&2
        exit 1
    fi
    for var in CONCORDIA_PORT_SRC CONCORDIA_PORT_PROJECT; do
        if [ -z "${!var:-}" ]; then
            echo "$var is unset: the private gate needs the reference port (see private/port-target.md and docs/guides/porting-from-godot.md, \"The private port gate\"). It fails, never skips." >&2
            exit 1
        fi
    done
    cargo nextest run --workspace --no-tests=fail --no-fail-fast --run-ignored only --no-capture \
        -E "binary_id(concordia-tests::integration) & test(/^port_${prefix}::/)"

# Accept new snapshots and golden images
bless:
    CONCORDIA_BLESS=1 cargo insta test --workspace --accept --test-runner nextest

# Trace a path-traced reference at full quality and record its baseline and noise (ADR-0090).
# Never in CI; review the image and numbers before committing.
bless-reference name:
    CONCORDIA_REFERENCE={{name}} cargo nextest run --release -p concordia-tests --test bless_reference --run-ignored only --no-capture

# Release-only perf smoke tests (fail on pathological regressions)
perf-smoke:
    cargo nextest run --workspace --release -E 'test(/^perf_smoke_/)'

# Budgets pass only on the reference Mac; elsewhere runs report `not_reference` (ADR-0089).
# Lamplight and the arena need their scripts built, the brazier hall its flipbook. Each scene is measured
# three times (`--runs 1` for a quick look).
# Measure every perf scene per pass on this GPU (release; reports in target/perf/)
perf *args: lamplight-build arena-build sparx-flipbook
    cargo build --release -q -p concordia-cli
    status=0; for scene in tests/perf/scenes/*.perf.ron; do \
        target/release/concordia perf run "$scene" {{args}} || status=$?; \
    done; exit $status

# Criterion benchmarks (record results in crates/<crate>/benches/BASELINE.md)
bench *args:
    cargo bench --workspace {{args}}

# Delete build outputs (stale variants pile up), keeping target/'s toolchains, fixtures and bench reports
clean-builds:
    rm -rf target/debug target/release target/lint target/mutants editor/src-tauri/target

# Free space cheaply: old incremental snapshots, the release build (perf and blessing only), golden
# review output, build units unused for 3 days (tools/disk/sweep.py); the next debug build
# recompiles only what changed
prune-builds:
    rm -rf target/debug/incremental target/release target/golden-review target/perf editor/src-tauri/target/debug/incremental
    @if [ -d target ]; then python3 -I tools/disk/sweep.py target; fi
    @echo "$(bash tools/disk/free_gb.sh target/ || echo '?') GB free on the disk holding target/"

# Free space and the size of the build folders
disk:
    @echo "$(bash tools/disk/free_gb.sh target/ || echo '?') GB free on the disk holding target/"
    @du -sh target target/debug target/debug/build target/debug/incremental target/release 2>/dev/null || true

# Build the non-Rust WASM gameplay modules (C++ with the pinned wasi-sdk and wit-bindgen; C# with
# componentize-dotnet, in a Linux container on macOS) into the WASM fixtures folder.
wasm-polyglot:
    tests/fixtures/polyglot/cpp/build.sh {{wasm_dir}}/wasm32-wasip2/release
    tests/fixtures/polyglot/csharp/build.sh {{wasm_dir}}/wasm32-wasip2/release

# Check the C++ and C# modules against the Rust conformance module, bit for bit (after `just wasm`).
polyglot-test: wasm-polyglot
    cargo nextest run -p concordia-script-wasm --test polyglot --run-ignored only

# Download the pinned Slang toolchain into target/toolchain/slang/ (prints its directory)
slang-fetch:
    tools/slang/fetch.sh

# Fetch the license-checked glTF sample models into target/gltf-sample-assets/ (prints its directory)
gltf-assets:
    tools/gltf/fetch.sh

# Regenerate jolt-sys bindings from the shim header (needs libclang, e.g. from Xcode)
jolt-bindgen:
    cargo run --quiet --manifest-path tools/jolt-bindgen/Cargo.toml --target-dir target/jolt-bindgen
    rustfmt --edition 2024 crates/jolt-sys/src/bindings.rs

# Everything CI runs
ci: lint test deny

# Mutation checks in parallel git worktrees (tools/mutants/run.py; 2 workers sharing CARGO_BUILD_JOBS)
mutants file workers="2":
    python3 -I tools/mutants/run.py {{file}} {{workers}}

# A phase's checks (affected tests only), or `just check full` at a milestone's end (tools/check.sh)
check mode="affected":
    tools/check.sh {{mode}}

# Create a crate from tools/templates/crate
new-crate name:
    tools/new-crate.sh {{name}}

# Regenerate the editor's TypeScript types from the engine schemas (committed; CI checks drift).
# The union of two projects' modules: m1-physics-stack's, then m12-rig's ([anim], [rig], [replay]).
editor-schemas: need-pnpm
    rm -rf target/editor-schemas
    cargo run -q -p concordia-cli -- schema --project examples/m1-physics-stack --out target/editor-schemas
    cargo run -q -p concordia-cli -- schema --project examples/m12-rig --out target/editor-schemas
    rm -rf editor/ui/tests/fixtures/schemas && mkdir -p editor/ui/tests/fixtures/schemas/methods && cp target/editor-schemas/*.schema.json editor/ui/tests/fixtures/schemas/
    cp target/editor-schemas/methods/rig.apply.params.schema.json editor/ui/tests/fixtures/schemas/methods/
    cd editor/ui && node scripts/gen-schemas.mjs ../../target/editor-schemas && pnpm exec prettier --write src/api/generated --log-level warn

# Editor UI: lint, unit tests, then browser end-to-end tests against a headless engine (macOS GPU).
editor-test: need-pnpm
    cd editor/ui && pnpm install --frozen-lockfile --ignore-scripts && pnpm lint && pnpm test
    cargo build -q -p concordia-cli -p concordia-player
    cd editor/ui && pnpm e2e

# M18's gate (an editor-only milestone): the whole editor suite (lint with the licence check, unit
# tests including every colour-literal and WCAG check, every e2e spec), then the gate spec on its own.
editor-gate: need-pnpm
    just editor-test
    cd editor/ui && pnpm exec playwright test tests/e2e/m18.spec.ts

# The behavior editor's gate (M23b): its engine and the page it serves are built first.
behavior-gate: need-pnpm test-room-build
    cargo build -p concordia-cli
    cd editor/ui && pnpm exec vite build && pnpm exec playwright test tests/e2e/behavior.spec.ts tests/e2e/behavior-panels.spec.ts tests/e2e/behavior-watch.spec.ts tests/e2e/m23b.spec.ts

# Editor UI dev server (pass ?engine=ws://127.0.0.1:<port>/?token=<token> from `concordia headless --ws`).
editor-dev: need-pnpm
    cd editor/ui && pnpm exec vite

# Production build of the editor UI.
editor-build: need-pnpm
    cd editor/ui && pnpm build

# Run the native editor on a project (builds the UI first); `just editor ""` opens the start screen.
editor project="examples/m1-physics-stack" : need-pnpm
    cd editor/ui && pnpm build
    # Play with client windows runs them with this.
    cargo build --release -p concordia-cli
    cargo run --manifest-path editor/src-tauri/Cargo.toml -- {{ if project == "" { "" } else { "--project " + project } }}

# The native shell's tests: engine host and the smoke test (macOS GPU, GUI session).
editor-shell-test : need-pnpm
    cd editor/ui && pnpm build
    cargo deny --manifest-path editor/src-tauri/Cargo.toml --config editor/src-tauri/deny.toml check
    cargo test --manifest-path editor/src-tauri/Cargo.toml

# Editor performance bench: release build, scenes of +0, +1k and +10k entities (macOS; the
# window stays on top for about a minute per size). Reports land in target/bench/<label>-<n>.json.
editor-bench label="current" : need-pnpm
    cd editor/ui && pnpm build
    cargo build --release --manifest-path editor/src-tauri/Cargo.toml
    for n in 0 1000 10000; do editor/src-tauri/target/release/concordia-editor --project examples/m1-physics-stack --bench target/bench/{{label}}-$n.json --bench-entities $n || exit 1; done
    python3 -I tools/bench/summary.py target/bench/{{label}}-0.json target/bench/{{label}}-1000.json target/bench/{{label}}-10000.json

# Fails early with a fix when pnpm is missing (it comes from Node's corepack).
[private]
need-pnpm:
    @command -v pnpm >/dev/null || { echo "pnpm not found: run 'corepack enable pnpm' once (or 'nvm use' the Node version that has it)." >&2; exit 1; }
