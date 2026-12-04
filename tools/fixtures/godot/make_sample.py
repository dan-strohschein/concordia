"""Writes examples/godot-sample, the MIT Godot 4.7 sample M5's gate imports (step 5.3, ADR-0126).

    python3 -I tools/fixtures/godot/make_sample.py [<sample dir>]

`just godot-sample` runs it, then imports the project in Godot and captures the oracle. The text
files (project, scenes, resources, scripts) are written here; the binary assets (glTF meshes and
the skinned character, PNG textures, the WAV) come from concordia-gen through the
`godot_sample_build assets` tool. Everything is deterministic: rerunning gives the same bytes.
Every file written is listed in GENERATED.ron; the only other files are Godot's own `.import` and
`.uid` sidecars, which are kept across reruns. Our own work, MIT.
"""
import json
import math
import os
import shutil
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
SAMPLE = os.path.join(ROOT, "examples", "godot-sample")
GENERATOR = "tools/fixtures/godot/make_sample.py"
SIDECARS = (".import", ".uid")

# Collision layers (bits): 1 world, 2 player, 3 props, 4 pickups.
WORLD, PLAYER, PROPS, PICKUPS = 1, 2, 4, 8
LAYER_NAMES = ["world", "player", "props", "pickups"]

LICENSE = """MIT License

Copyright (c) 2026 The Concordia authors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
"""

# An editor plugin of our own (M5 5.13): the licence report's Godot addon evidence (its own MIT
# LICENSE file and plugin.cfg metadata). It isn't enabled, so the game never loads it.
ADDON_PLUGIN_CFG = """[plugin]

name="Grove Tools"
description="An editor plugin of Concordia's M5 Godot sample (MIT)."
author="The Concordia authors"
version="1.0.0"
script="plugin.gd"
"""

ADDON_PLUGIN_GD = """@tool
extends EditorPlugin
## Grove Tools: an empty editor plugin; the licence report lists its addon folder.
"""

README = """# Godot sample: Grove

A tiny Godot 4.7 level, our own MIT work, that Concordia's M5 importer is tested on (ADR-0126).
**Generated:** don't edit it by hand. `just godot-sample` rewrites it with
`tools/fixtures/godot/make_sample.py` (binary assets from `concordia-gen`), lets Godot import it,
captures the oracle (`tests/fixtures/godot/oracle`) and updates `tests/fixtures/fixtures.lock.ron`.
`GENERATED.ron` lists every file and what made it; the rest are Godot's `.import`/`.uid` sidecars.

Open it in Godot 4.7 and run it: the player walks a scripted path (`input/walk.inputs`), collects
the gem (score 1) and opens the door.

## What's in it
- `scenes/grove.tscn`: ground, wall, pillar and boulder (glTF), a sun and a lantern, two cameras,
  `WorldEnvironment` (fog, glow), a static floor and wall, the player (`CharacterBody3D`, M12's
  mannequin with an `AnimationTree`: an idle/walk state machine, a `OneShot` and a `Blend2`), a
  falling crate (`RigidBody3D`), the door and its trigger, a `NavigationRegion3D` with a baked
  mesh and a `NavigationAgent3D`, and a `Control` HUD.
- `scenes/pickup.tscn`: the gem (`Area3D`, `pickup.gd`), its particles (`GPUParticles3D`) and its
  sound (`AudioStreamPlayer3D` on the `SFX` bus), instanced in the grove with overrides.
- `materials/`: `StandardMaterial3D` with `uv1_scale` (ground), triplanar (boulder), an offset UV
  (crate), an emissive gem, and a `ShaderMaterial` (`shaders/toon.gdshader`, the stand-in case).
- `data/loot.tres`: a `script_class` resource (`LootTable`).
- `scripts/`: typed GDScript: `game_state.gd` (the `GameState` autoload), `pickup.gd`,
  `mover.gd`, `door.gd`, `loot_table.gd`.
- `project.godot`: an input map, the autoload, layer names, Jolt physics at a fixed 60 Hz.
- `addons/grove_tools/`: an editor plugin of our own (not enabled) with its own MIT `LICENSE` and
  a `plugin.cfg`, the licence report's addon evidence (M5 5.13).

## Godot defaults that differ from Unreal's (by design; the importer writes them explicitly)
- Axes and units: Godot is +Y up, right-handed, forward is −Z, 1 unit = 1 m. Unreal is +Z up,
  left-handed, forward is +X, 1 unit = 1 cm.
- Rotations: Godot's Euler order is YXZ, in radians in scripts.
- `AnimationNodeOneShot` and transitions default `break_loop_at_end` to false; Concordia's format
  (following Unreal) defaults it to true (ADR-0282).
- State machines have no per-tick transition limit in Godot; Unreal's state machines have one
  (`max_transitions_per_tick`, ADR-0282 point 11).
- Cross-fade curves shape the outgoing weight in Godot and the incoming one in Concordia
  (ADR-0282 point 4).
- Lights use Godot's arbitrary energy units, not Unreal's physical units (lux, candela).
- `StandardMaterial3D` has an explicit UV1 scale/offset and triplanar switch; Unreal does the same
  in the material graph.
- Physics ticks are fixed per project (60 here); Unreal substeps a variable frame by default.
"""

GITIGNORE = "# Godot's import cache: rebuilt by `godot --import`.\n.godot/\n"


def fmt(x):
    """A float as Godot's text format writes it: shortest round trip, integers without '.0'."""
    if isinstance(x, bool):
        return "true" if x else "false"
    if isinstance(x, int):
        return str(x)
    x = 0.0 if abs(x) < 1e-12 else x
    r = repr(round(x, 6))
    return r[:-2] if r.endswith(".0") else r


def vec3(v):
    return "Vector3(%s)" % ", ".join(fmt(c) for c in v)


def color(c):
    return "Color(%s)" % ", ".join(fmt(x) for x in c)


def normalize(v):
    n = math.sqrt(sum(c * c for c in v))
    return [c / n for c in v]


def cross(a, b):
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]


def transform(basis_columns, origin):
    """Transform3D text: the basis by rows, then the origin."""
    x, y, z = basis_columns
    rows = [[x[i], y[i], z[i]] for i in range(3)]
    return "Transform3D(%s)" % ", ".join(fmt(c) for c in sum(rows, []) + list(origin))


def at(origin):
    return transform([[1, 0, 0], [0, 1, 0], [0, 0, 1]], origin)


def yaw(degrees, origin):
    a = math.radians(degrees)
    c, s = math.cos(a), math.sin(a)
    return transform([[c, 0, -s], [0, 1, 0], [s, 0, c]], origin)


def look_at(eye, target, up=(0, 1, 0)):
    """A camera or light at `eye` looking at `target` (Godot looks along −Z)."""
    z = normalize([e - t for e, t in zip(eye, target)])
    x = normalize(cross(up, z))
    return transform([x, cross(z, x), z], eye)


# Built-in properties typed NodePath; any other NodePath value is a script's node export, which
# Godot lists in the node's `node_paths` so it resolves to the node on instancing.
NODE_PATH_PROPS = {"root_node", "anim_player"}


class Scene:
    """A `.tscn` or `.tres` written in Godot's text format (format 3), in declaration order."""

    def __init__(self, header):
        self.header = header
        self.ext = []
        self.ext_ids = {}
        self.subs = []
        self.body = []

    def ext_resource(self, kind, path):
        """The id of `path`, declared once per file."""
        if path not in self.ext_ids:
            rid = "%d_%s" % (len(self.ext) + 1, os.path.splitext(os.path.basename(path))[0])
            self.ext.append('[ext_resource type="%s" path="res://%s" id="%s"]' % (kind, path, rid))
            self.ext_ids[path] = rid
        return 'ExtResource("%s")' % self.ext_ids[path]

    def sub_resource(self, kind, name, props):
        rid = "%s_%s" % (kind, name)
        self.subs.append(section('[sub_resource type="%s" id="%s"]' % (kind, rid), props))
        return 'SubResource("%s")' % rid

    def node(self, name, kind=None, parent=None, props=(), instance=None, index=None):
        attrs = ['name="%s"' % name]
        if kind:
            attrs.append('type="%s"' % kind)
        if parent is not None:
            attrs.append('parent="%s"' % parent)
        if index is not None:
            attrs.append('index="%d"' % index)
        if instance:
            attrs.append("instance=%s" % instance)
        node_paths = [k for k, v in props if v.startswith("NodePath(") and k not in NODE_PATH_PROPS]
        if node_paths:
            attrs.append("node_paths=PackedStringArray(%s)" % ", ".join('"%s"' % k for k in node_paths))
        self.body.append(section("[node %s]" % " ".join(attrs), props))

    def resource(self, props):
        self.body.append(section("[resource]", props))

    def raw(self, text):
        self.body.append(text)

    def text(self):
        blocks = [self.header] + (["\n".join(self.ext)] if self.ext else []) + self.subs + self.body
        return "\n\n".join(blocks) + "\n"


def section(header, props):
    return "\n".join([header] + ["%s = %s" % (k, v) for k, v in props])


def gd_scene():
    return Scene("[gd_scene format=3]")


def gd_resource(kind, script_class=None):
    extra = ' script_class="%s"' % script_class if script_class else ""
    return Scene('[gd_resource type="%s"%s format=3]' % (kind, extra))


# ---- project.godot ------------------------------------------------------------------------

KEYS = {"move_forward": (87, 119), "move_back": (83, 115), "move_left": (65, 97),
        "move_right": (68, 100), "interact": (69, 101)}


def key_event(physical, unicode):
    fields = [("resource_local_to_scene", "false"), ("resource_name", '""'), ("device", "-1"),
              ("window_id", "0"), ("alt_pressed", "false"), ("shift_pressed", "false"),
              ("ctrl_pressed", "false"), ("meta_pressed", "false"), ("pressed", "false"),
              ("keycode", "0"), ("physical_keycode", str(physical)), ("key_label", "0"),
              ("unicode", str(unicode)), ("location", "0"), ("echo", "false"), ("script", "null")]
    return "Object(InputEventKey,%s)" % ",".join('"%s":%s' % kv for kv in fields)


def project_godot():
    lines = [
        "; Engine configuration file (Concordia's M5 Godot sample, generated by %s)." % GENERATOR,
        "",
        "config_version=5",
        "",
        "[application]",
        "",
        'config/name="Grove"',
        'config/description="Concordia\'s M5 Godot sample (MIT)."',
        'run/main_scene="res://scenes/grove.tscn"',
        'config/features=PackedStringArray("4.7")',
        "",
        "[autoload]",
        "",
        'GameState="*res://scripts/game_state.gd"',
        "",
        "[display]",
        "",
        "window/size/viewport_width=1280",
        "window/size/viewport_height=720",
        'window/stretch/mode="canvas_items"',
        'window/stretch/aspect="expand"',
        "",
        "[input]",
        "",
    ]
    for action, (physical, unicode) in KEYS.items():
        lines.append('%s={\n"deadzone": 0.2,\n"events": [%s\n]\n}' % (action, key_event(physical, unicode)))
    lines += ["", "[layer_names]", ""]
    lines += ['3d_physics/layer_%d="%s"' % (i + 1, n) for i, n in enumerate(LAYER_NAMES)]
    lines += ["", "[physics]", "", 'common/physics_ticks_per_second=60',
              "common/max_physics_steps_per_frame=1", '3d/physics_engine="Jolt Physics"', ""]
    return "\n".join(lines)


# ---- resources ----------------------------------------------------------------------------

def standard_material(texture, props):
    r = gd_resource("StandardMaterial3D")
    tex = r.ext_resource("Texture2D", texture) if texture else None
    rows = ([("albedo_texture", tex)] if tex else []) + props
    r.resource(rows)
    return r.text()


def toon_material():
    r = gd_resource("ShaderMaterial")
    shader = r.ext_resource("Shader", "shaders/toon.gdshader")
    r.resource([("render_priority", "0"), ("shader", shader),
                ("shader_parameter/base_color", color([0.55, 0.42, 0.3, 1])),
                ("shader_parameter/bands", "3")])
    return r.text()


TOON_SHADER = """// A banded (toon) diffuse: the sample's custom shader, which Concordia maps to a stand-in.
shader_type spatial;

uniform vec4 base_color : source_color = vec4(0.55, 0.42, 0.3, 1.0);
uniform int bands = 3;

void fragment() {
\tALBEDO = base_color.rgb;
\tROUGHNESS = 0.8;
}

void light() {
\tfloat lit = clamp(dot(NORMAL, LIGHT), 0.0, 1.0);
\tfloat stepped = floor(lit * float(bands)) / float(bands);
\tDIFFUSE_LIGHT += stepped * ATTENUATION * LIGHT_COLOR * ALBEDO;
}
"""


def bus_layout():
    r = gd_resource("AudioBusLayout")
    reverb = r.sub_resource("AudioEffectReverb", "sfx", [
        ('resource_name', '"Reverb"'), ("room_size", "0.4"), ("wet", "0.2")])
    rows = []
    for i, (name, volume, effect) in enumerate([("SFX", -3.0, reverb), ("Music", -6.0, None)], 1):
        rows += [("bus/%d/name" % i, '&"%s"' % name), ("bus/%d/solo" % i, "false"),
                 ("bus/%d/mute" % i, "false"), ("bus/%d/bypass_fx" % i, "false"),
                 ("bus/%d/volume_db" % i, fmt(volume)), ("bus/%d/send" % i, '&"Master"')]
        if effect:
            rows += [("bus/%d/effect/0/effect" % i, effect), ("bus/%d/effect/0/enabled" % i, "true")]
    r.resource(rows)
    return r.text()


def loot_resource():
    r = gd_resource("Resource", script_class="LootTable")
    script = r.ext_resource("Script", "scripts/loot_table.gd")
    r.resource([("script", script),
                ("items", 'PackedStringArray("gem", "coin", "feather")'),
                ("weights", "PackedInt32Array(1, 5, 2)")])
    return r.text()


# ---- scripts ------------------------------------------------------------------------------

SCRIPTS = {
    "scripts/game_state.gd": '''extends Node
## The run's state (autoload `GameState`): the score.

signal score_changed(score: int)

var score: int = 0


## Adds `amount` to the score.
func add_score(amount: int) -> void:
\tscore += amount
\tscore_changed.emit(score)
''',
    "scripts/loot_table.gd": '''class_name LootTable
extends Resource
## Items a pickup can hold, with integer weights.

@export var items: PackedStringArray = PackedStringArray()
@export var weights: PackedInt32Array = PackedInt32Array()


## The item a roll in 0..total_weight() lands on.
func pick(roll: int) -> String:
\tvar left := roll
\tfor i in items.size():
\t\tleft -= weights[i]
\t\tif left < 0:
\t\t\treturn items[i]
\treturn ""


## The sum of the weights.
func total_weight() -> int:
\tvar total := 0
\tfor w in weights:
\t\ttotal += w
\treturn total
''',
    "scripts/pickup.gd": '''extends Area3D
## A collectable gem: bobs and spins; the player's overlap adds to the score and deactivates it.

signal collected

@export var score_value: int = 1
@export var bob_height: float = 0.15
@export var bob_hz: float = 0.5
@export var spin_degrees_per_second: float = 90.0
@export var loot: LootTable

var active: bool = true
var _tick: int = 0

@onready var _gem: Node3D = $Gem
@onready var _sound: AudioStreamPlayer3D = $Sound


func _ready() -> void:
\tbody_entered.connect(_on_body_entered)


func _physics_process(_delta: float) -> void:
\tif not active:
\t\treturn
\t_tick += 1
\tvar t := float(_tick) / Engine.physics_ticks_per_second
\t_gem.position.y = bob_height * sin(TAU * bob_hz * t)
\t_gem.rotation.y = wrapf(deg_to_rad(spin_degrees_per_second) * t, -PI, PI)


func _on_body_entered(_body: Node3D) -> void:
\tif not active:
\t\treturn
\tactive = false
\tGameState.add_score(score_value)
\tset_deferred("monitoring", false)
\t_gem.hide()
\t_sound.play()
\tcollected.emit()
''',
    "scripts/mover.gd": '''extends CharacterBody3D
## Moves the player from a scripted input file, one physics tick at a time.
## Each line of the file is `<tick> <action> press|release` (ticks from 1; `#` starts a comment).

@export_file("*.inputs") var input_path: String = ""
@export var speed: float = 4.0
@export var animation_tree: AnimationTree

var _tick: int = 0
var _events: Dictionary = {}

@onready var _gravity: float = ProjectSettings.get_setting("physics/3d/default_gravity")


func _ready() -> void:
\tif input_path != "":
\t\t_events = _read_events(input_path)


func _physics_process(delta: float) -> void:
\t_tick += 1
\tfor event: Array in _events.get(_tick, []):
\t\tif event[1]:
\t\t\tInput.action_press(event[0])
\t\telse:
\t\t\tInput.action_release(event[0])
\tvar input := Input.get_vector("move_left", "move_right", "move_forward", "move_back")
\tvelocity.x = input.x * speed
\tvelocity.z = input.y * speed
\tvelocity.y = 0.0 if is_on_floor() else velocity.y - _gravity * delta
\tmove_and_slide()
\t_animate(input != Vector2.ZERO)


func _animate(moving: bool) -> void:
\tif animation_tree == null:
\t\treturn
\tanimation_tree.set("parameters/locomotion/conditions/moving", moving)
\tanimation_tree.set("parameters/locomotion/conditions/stopped", not moving)


func _read_events(path: String) -> Dictionary:
\tvar events := {}
\tfor line in FileAccess.get_file_as_string(path).split("\\n"):
\t\tvar words := line.get_slice("#", 0).split(" ", false)
\t\tif words.size() != 3:
\t\t\tcontinue
\t\tvar tick := words[0].to_int()
\t\tif not events.has(tick):
\t\t\tevents[tick] = []
\t\tevents[tick].append([words[1], words[2] == "press"])
\treturn events
''',
    "scripts/door.gd": '''extends Node3D
## A door that swings open about its hinge once a body enters its trigger.

signal opened

@export var hinge: Node3D
@export var trigger: Area3D
@export var open_yaw_degrees: float = -100.0
@export var speed_degrees_per_second: float = 90.0

var is_open: bool = false


func _ready() -> void:
\ttrigger.body_entered.connect(_on_body_entered)


func _physics_process(delta: float) -> void:
\tif not is_open:
\t\treturn
\tvar target := deg_to_rad(open_yaw_degrees)
\thinge.rotation.y = move_toward(hinge.rotation.y, target, deg_to_rad(speed_degrees_per_second) * delta)


func _on_body_entered(_body: Node3D) -> void:
\tif is_open:
\t\treturn
\tis_open = true
\topened.emit()
''',
}

WALK_INPUTS = """# The trace's scripted input (mover.gd): <physics tick> <action> press|release.
# Walk to the gem, then right, then up to the door's trigger.
1 move_forward press
90 move_forward release
91 move_right press
150 move_right release
151 move_forward press
210 move_forward release
"""


# ---- scenes -------------------------------------------------------------------------------

def glb_override(scene, name, parent, glb, xform, material):
    """An instanced glTF with a material on its mesh (editable children)."""
    path = name if parent == "." else "%s/%s" % (parent, name)
    scene.node(name, parent=parent, instance=scene.ext_resource("PackedScene", glb),
               props=[("transform", xform)])
    scene.node("mesh", parent=path, index=0, props=[("surface_material_override/0", material)])
    return path


def pickup_scene():
    s = gd_scene()
    script = s.ext_resource("Script", "scripts/pickup.gd")
    loot = s.ext_resource("Resource", "data/loot.tres")
    gem = s.ext_resource("Material", "materials/gem.tres")
    sound = s.ext_resource("AudioStream", "sounds/pickup.wav")
    spark = s.ext_resource("Texture2D", "textures/spark.png")
    shape = s.sub_resource("SphereShape3D", "pickup", [("radius", "0.6")])
    process = s.sub_resource("ParticleProcessMaterial", "sparkles", [
        ("emission_shape", "1"), ("emission_sphere_radius", "0.3"),
        ("direction", vec3([0, 1, 0])), ("spread", "30.0"),
        ("initial_velocity_min", "0.5"), ("initial_velocity_max", "1.0"),
        ("gravity", vec3([0, -1, 0])), ("scale_min", "0.5"), ("scale_max", "1.0"),
        ("color", color([1, 0.85, 0.5, 1]))])
    quad_material = s.sub_resource("StandardMaterial3D", "spark", [
        ("transparency", "1"), ("shading_mode", "0"), ("vertex_color_use_as_albedo", "true"),
        ("albedo_texture", spark), ("billboard_mode", "3"),
        ("billboard_keep_scale", "true")])
    quad = s.sub_resource("QuadMesh", "spark", [("material", quad_material),
                                                 ("size", "Vector2(0.15, 0.15)")])
    s.node("Pickup", "Area3D", props=[
        ("collision_layer", str(PICKUPS)), ("collision_mask", str(PLAYER)),
        ("script", script), ("loot", loot)])
    s.node("Shape", "CollisionShape3D", ".", [("shape", shape)])
    glb_override(s, "Gem", ".", "assets/gem.glb", at([0, 0, 0]), gem)
    s.node("Sparkles", "GPUParticles3D", ".", [
        ("amount", "16"), ("lifetime", "1.2"), ("fixed_fps", "30"),
        ("visibility_aabb", "AABB(-1, -1, -1, 2, 2.5, 2)"),
        ("process_material", process), ("draw_pass_1", quad)])
    s.node("Sound", "AudioStreamPlayer3D", ".", [
        ("stream", sound), ("bus", '&"SFX"'), ("unit_size", "4.0")])
    s.raw('[editable path="Gem"]')
    return s.text()


def environment(s):
    env = s.sub_resource("Environment", "grove", [
        ("background_mode", "1"), ("background_color", color([0.55, 0.68, 0.8, 1])),
        ("ambient_light_source", "2"), ("ambient_light_color", color([0.6, 0.65, 0.7, 1])),
        ("ambient_light_energy", "0.5"), ("tonemap_mode", "2"),
        ("glow_enabled", "true"), ("glow_intensity", "0.6"), ("glow_bloom", "0.1"),
        ("fog_enabled", "true"), ("fog_light_color", color([0.7, 0.75, 0.8, 1])),
        ("fog_density", "0.02")])
    s.node("WorldEnvironment", "WorldEnvironment", ".", [("environment", env)])


def lights_and_cameras(s):
    s.node("Sun", "DirectionalLight3D", ".", [
        ("transform", look_at([6, 10, 4], [0, 0, 0])), ("light_energy", "1.2"),
        ("shadow_enabled", "true")])
    s.node("Lantern", "OmniLight3D", ".", [
        ("transform", at([2, 2.5, 1])), ("light_color", color([1, 0.8, 0.55, 1])),
        ("light_energy", "2.0"), ("omni_range", "6.0")])
    s.node("Camera", "Camera3D", ".", [
        ("transform", look_at([0, 7, 13], [0, 0, 1])), ("current", "true"), ("fov", "60.0")])
    s.node("OverviewCamera", "Camera3D", ".", [
        ("transform", look_at([0, 24, 0.001], [0, 0, 0])), ("fov", "50.0")])


def static_world(s, box):
    s.node("Floor", "StaticBody3D", ".", [
        ("collision_layer", str(WORLD)), ("collision_mask", "0")])
    s.node("Shape", "CollisionShape3D", "Floor", [
        ("transform", at([0, -0.25, 0])), ("shape", box("floor", [24, 0.5, 24]))])
    glb_override(s, "Ground", "Floor", "assets/ground.glb", at([0, -0.25, 0]),
                 s.ext_resource("Material", "materials/ground.tres"))
    s.node("Wall", "StaticBody3D", ".", [
        ("transform", at([0, 1.5, -6])), ("collision_layer", str(WORLD)),
        ("collision_mask", "0")])
    s.node("Shape", "CollisionShape3D", "Wall", [("shape", box("wall", [6, 3, 0.5]))])
    glb_override(s, "Mesh", "Wall", "assets/wall.glb", at([0, 0, 0]),
                 s.ext_resource("Material", "materials/rock.tres"))


def props(s, box):
    toon = s.ext_resource("Material", "materials/toon.tres")
    glb_override(s, "Pillar", ".", "assets/pillar.glb", at([-5, 1.5, -2]), toon)
    rock = s.ext_resource("Material", "materials/rock.tres")
    glb_override(s, "Boulder", ".", "assets/boulder.glb", at([6, 0.5, 3]), rock)
    s.node("Crate", "RigidBody3D", ".", [
        ("transform", yaw(20, [-4, 2, 2])), ("collision_layer", str(PROPS)),
        ("collision_mask", str(WORLD | PLAYER | PROPS)), ("mass", "8.0")])
    s.node("Shape", "CollisionShape3D", "Crate", [("shape", box("crate", [1, 1, 1]))])
    glb_override(s, "Mesh", "Crate", "assets/crate.glb", at([0, 0, 0]),
                 s.ext_resource("Material", "materials/crate.tres"))


def animation_tree(s):
    """The character's tree: state machine (idle, walk) → Blend2 (with idle) → OneShot (walk)."""
    anim = lambda name, clip: s.sub_resource("AnimationNodeAnimation", name,
                                             [("animation", '&"%s"' % clip)])
    idle, walk = anim("idle", "idle"), anim("walk", "walk")
    start = s.sub_resource("AnimationNodeStateMachineTransition", "start",
                           [("advance_mode", "2")])
    to_walk = s.sub_resource("AnimationNodeStateMachineTransition", "to_walk", [
        ("xfade_time", "0.2"), ("advance_mode", "2"), ("advance_condition", '&"moving"')])
    to_idle = s.sub_resource("AnimationNodeStateMachineTransition", "to_idle", [
        ("xfade_time", "0.3"), ("advance_mode", "2"), ("advance_condition", '&"stopped"')])
    machine = s.sub_resource("AnimationNodeStateMachine", "locomotion", [
        ("states/idle/node", idle), ("states/idle/position", "Vector2(300, 100)"),
        ("states/walk/node", walk), ("states/walk/position", "Vector2(500, 100)"),
        ("transitions", '["Start", "idle", %s, "idle", "walk", %s, "walk", "idle", %s]'
         % (start, to_walk, to_idle))])
    lean = anim("lean", "idle")
    blend = s.sub_resource("AnimationNodeBlend2", "lean", [])
    wave = anim("wave", "walk")
    shot = s.sub_resource("AnimationNodeOneShot", "wave", [
        ("fadein_time", "0.2"), ("fadeout_time", "0.3")])
    tree = s.sub_resource("AnimationNodeBlendTree", "character", [
        ("nodes/locomotion/node", machine), ("nodes/locomotion/position", "Vector2(0, 100)"),
        ("nodes/lean_anim/node", lean), ("nodes/lean_anim/position", "Vector2(0, 300)"),
        ("nodes/lean/node", blend), ("nodes/lean/position", "Vector2(250, 150)"),
        ("nodes/wave_anim/node", wave), ("nodes/wave_anim/position", "Vector2(250, 350)"),
        ("nodes/wave/node", shot), ("nodes/wave/position", "Vector2(500, 150)"),
        ("nodes/output/position", "Vector2(750, 150)"),
        ("node_connections", '[&"lean", 0, &"locomotion", &"lean", 1, &"lean_anim", '
                             '&"output", 0, &"wave", &"wave", 0, &"lean", &"wave", 1, &"wave_anim"]')])
    return tree


def player(s):
    capsule = s.sub_resource("CapsuleShape3D", "player", [("radius", "0.4"), ("height", "1.8")])
    s.node("Player", "CharacterBody3D", ".", [
        ("transform", at([0, 0.05, 6])), ("collision_layer", str(PLAYER)),
        ("collision_mask", str(WORLD | PROPS)),
        ("script", s.ext_resource("Script", "scripts/mover.gd")),
        ("input_path", '"res://input/walk.inputs"'), ("speed", "4.0"),
        ("animation_tree", 'NodePath("AnimationTree")')])
    s.node("Shape", "CollisionShape3D", "Player", [
        ("transform", at([0, 0.9, 0])), ("shape", capsule)])
    s.node("Character", parent="Player", instance=s.ext_resource("PackedScene", "assets/mannequin.glb"),
           props=[("transform", yaw(180, [0, 0, 0]))])
    s.node("mesh", parent="Player/Character/Skeleton3D", index=0, props=[
        ("surface_material_override/0", s.ext_resource("Material", "materials/character.tres"))])
    s.node("AnimationTree", "AnimationTree", "Player", [
        ("root_node", 'NodePath("../Character")'), ("tree_root", animation_tree(s)),
        ("anim_player", 'NodePath("../Character/AnimationPlayer")'),
        ("parameters/locomotion/conditions/moving", "false"),
        ("parameters/locomotion/conditions/stopped", "true"),
        ("parameters/lean/blend_amount", "0.25")])
    s.node("Agent", "NavigationAgent3D", "Player", [
        ("target_position", vec3([4, 0, -9])), ("radius", "0.4"), ("height", "1.8"),
        ("max_speed", "4.0")])


def door(s, box):
    s.node("Door", "Node3D", ".", [
        ("transform", at([3, 0, -6])), ("script", s.ext_resource("Script", "scripts/door.gd")),
        ("hinge", 'NodePath("Hinge")'), ("trigger", 'NodePath("Trigger")'),
        ("open_yaw_degrees", "-100.0"), ("speed_degrees_per_second", "90.0")])
    s.node("Hinge", "Node3D", "Door")
    glb_override(s, "Panel", "Door/Hinge", "assets/door.glb", at([1, 1.3, 0]),
                 s.ext_resource("Material", "materials/crate.tres"))
    s.node("Trigger", "Area3D", "Door", [
        ("transform", at([1, 1, 1.5])), ("collision_layer", "0"),
        ("collision_mask", str(PLAYER))])
    s.node("Shape", "CollisionShape3D", "Door/Trigger", [("shape", box("trigger", [3, 2, 3]))])


# The navigation mesh, as Godot bakes it (y = 0, cell size 0.25): the ground inside a 0.5 m
# margin, around the wall and the closed door (x -3.5..5.5 at z -6.5..-5.5), in four convex
# polygons that share their edges.
NAV_VERTICES = [
    (-11.5, -5.5), (-3.5, -5.5), (5.5, -5.5), (11.5, -5.5), (11.5, 11.5), (-11.5, 11.5),
    (-11.5, -6.5), (-3.5, -6.5), (5.5, -6.5), (11.5, -6.5), (11.5, -11.5), (-11.5, -11.5),
]
NAV_POLYGONS = [(5, 4, 3, 2, 1, 0), (0, 1, 7, 6), (2, 3, 9, 8), (6, 7, 8, 9, 10, 11)]


def navigation(s):
    vertices = ", ".join("%s, 0, %s" % (fmt(x), fmt(z)) for x, z in NAV_VERTICES)
    polygons = ", ".join("PackedInt32Array(%s)" % ", ".join(map(str, p)) for p in NAV_POLYGONS)
    mesh = s.sub_resource("NavigationMesh", "grove", [
        ("vertices", "PackedVector3Array(%s)" % vertices), ("polygons", "[%s]" % polygons),
        ("agent_radius", "0.5"), ("agent_height", "1.8")])
    s.node("Navigation", "NavigationRegion3D", ".", [("navigation_mesh", mesh)])


def hud(s):
    s.node("HUD", "Control", ".", [
        ("layout_mode", "3"), ("anchors_preset", "15"), ("anchor_right", "1.0"),
        ("anchor_bottom", "1.0"), ("grow_horizontal", "2"), ("grow_vertical", "2"),
        ("mouse_filter", "2")])
    s.node("Score", "Label", "HUD", [
        ("layout_mode", "0"), ("offset_left", "16.0"), ("offset_top", "16.0"),
        ("offset_right", "216.0"), ("offset_bottom", "48.0"), ("text", '"Score: 0"')])
    s.node("Health", "ProgressBar", "HUD", [
        ("layout_mode", "0"), ("offset_left", "16.0"), ("offset_top", "56.0"),
        ("offset_right", "216.0"), ("offset_bottom", "80.0"), ("value", "80.0")])


def grove_scene():
    s = gd_scene()
    box = lambda name, size: s.sub_resource("BoxShape3D", name, [("size", vec3(size))])
    s.node("Grove", "Node3D")
    environment(s)
    lights_and_cameras(s)
    static_world(s, box)
    props(s, box)
    player(s)
    door(s, box)
    pickup = s.ext_resource("PackedScene", "scenes/pickup.tscn")
    s.node("Gem", parent=".", instance=pickup, props=[
        ("transform", at([0, 1, 0])), ("bob_height", "0.2"), ("spin_degrees_per_second", "120.0")])
    navigation(s)
    hud(s)
    for path in ["Floor/Ground", "Wall/Mesh", "Pillar", "Boulder", "Crate/Mesh", "Player/Character",
                 "Door/Hinge/Panel"]:
        s.raw('[editable path="%s"]' % path)
    return s.text()


# ---- the sample ---------------------------------------------------------------------------

def text_files():
    files = {
        ".gitignore": GITIGNORE,
        "LICENSE": LICENSE,
        "README.md": README,
        "addons/grove_tools/LICENSE": LICENSE,
        "addons/grove_tools/plugin.cfg": ADDON_PLUGIN_CFG,
        "addons/grove_tools/plugin.gd": ADDON_PLUGIN_GD,
        "project.godot": project_godot(),
        "default_bus_layout.tres": bus_layout(),
        "data/loot.tres": loot_resource(),
        "input/walk.inputs": WALK_INPUTS,
        "shaders/toon.gdshader": TOON_SHADER,
        "materials/toon.tres": toon_material(),
        "materials/ground.tres": standard_material("textures/ground_albedo.png", [
            ("roughness", "0.9"), ("uv1_scale", vec3([6, 6, 1]))]),
        "materials/rock.tres": standard_material("textures/rock_albedo.png", [
            ("roughness", "0.85"), ("uv1_scale", vec3([0.5, 0.5, 0.5])),
            ("uv1_triplanar", "true"), ("uv1_triplanar_sharpness", "2.0")]),
        "materials/crate.tres": standard_material("textures/crate_albedo.png", [
            ("roughness", "0.7"), ("uv1_offset", vec3([0.25, 0, 0]))]),
        "materials/character.tres": standard_material(None, [
            ("albedo_color", color([0.85, 0.62, 0.45, 1])), ("roughness", "0.6")]),
        "materials/gem.tres": standard_material(None, [
            ("albedo_color", color([0.3, 0.8, 1, 1])), ("metallic", "0.6"),
            ("roughness", "0.2"), ("emission_enabled", "true"),
            ("emission", color([0.2, 0.6, 1, 1])), ("emission_energy_multiplier", "1.5")]),
        "scenes/pickup.tscn": pickup_scene(),
        "scenes/grove.tscn": grove_scene(),
    }
    files.update(SCRIPTS)
    return files


def clean(sample):
    """Removes everything but Godot's import cache and sidecars, so dropped files disappear."""
    for entry in os.listdir(sample):
        path = os.path.join(sample, entry)
        if entry == ".godot":
            continue
        if os.path.isdir(path):
            clean(path)
            if not os.listdir(path):
                os.rmdir(path)
        elif not entry.endswith(SIDECARS):
            os.remove(path)


def drop_orphan_sidecars(sample):
    for folder, _, names in os.walk(sample):
        if ".godot" in os.path.relpath(folder, sample).split(os.sep):
            continue
        for name in names:
            owner = next((name[: -len(s)] for s in SIDECARS if name.endswith(s)), None)
            if owner is not None and not os.path.exists(os.path.join(folder, owner)):
                os.remove(os.path.join(folder, name))


def write_text(sample, files):
    for path, text in sorted(files.items()):
        full = os.path.join(sample, path)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)


def write_assets(sample):
    cargo = os.environ.get("CARGO", "cargo")
    out = subprocess.run(
        [cargo, "run", "-q", "-p", "concordia-tests", "--bin", "godot_sample_build", "--",
         "assets", sample], cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout
    return json.loads(out)


def ron_string(s):
    return json.dumps(s, ensure_ascii=False)


def manifest(entries):
    lines = ["(", "    files: ["]
    for e in sorted(entries, key=lambda e: e["path"]):
        lines += ["        (", "            path: %s," % ron_string(e["path"]),
                  "            source: %s," % ron_string(e["source"]), "        ),"]
    lines += ["    ],", "    generator: %s," % ron_string(GENERATOR), '    license: "MIT",', ")", ""]
    return "\n".join(lines)


def main(argv):
    if len(argv) > 2:
        sys.exit("usage: make_sample.py [<sample dir>]")
    sample = os.path.abspath(argv[1]) if len(argv) == 2 else SAMPLE
    os.makedirs(sample, exist_ok=True)
    clean(sample)
    files = text_files()
    write_text(sample, files)
    entries = write_assets(sample)
    entries += [{"path": p, "source": "make_sample.py"} for p in files]
    write_text(sample, {"GENERATED.ron": manifest(entries)})
    drop_orphan_sidecars(sample)
    print("make_sample: wrote %d files to %s" % (len(entries) + 1, os.path.relpath(sample, ROOT)))


if __name__ == "__main__":
    main(sys.argv)
