"""`build_sample` lays out the Unreal sample from `sample.py` through the (stub) editor, so that
the exporter reads back the same records the synthetic bundle is written from."""

import os

import pytest

import unreal
from concordia_exporter import build_sample, editor, paths, sample


def _assets(tmp_path):
    names = [n + ".glb" for n in sample.MESHES] + [n + ".png" for n in sample.TEXTURES] + ["S_Chime.wav"]
    for name in names:
        (tmp_path / name).write_bytes(b"stub")
    return str(tmp_path)


def _engine_content():
    unreal.reset()
    for path in (sample.CUBE, sample.BASIC_MATERIAL, sample.DEFAULT_TEXTURE, sample.DEFAULT_NORMAL):
        unreal.add_asset(unreal.Object(path))


@pytest.fixture
def project():
    """An editor with the engine content the layout uses and the hand-made BP_Door."""
    _engine_content()
    unreal.add_asset(unreal.Blueprint(sample.BP_DOOR))
    return unreal


def _layout():
    return {r.path: r for r in sample.actors(None)}


def _component(actor, record):
    """The actor's component a layout component describes: the root, or one by name."""
    if record.attach_parent is None:
        return actor.get_editor_property("root_component")
    return next(c for c in actor.get_components_by_class(unreal.ActorComponent) if c.get_name() == record.name)


def test_build_sample_imports_assets_and_makes_materials(project, tmp_path):
    build_sample.build(_assets(tmp_path))
    for path in list(sample.MESHES.values()) + list(sample.TEXTURES.values()) + [sample.SOUND]:
        assert unreal.load_asset(path) is not None, path
    normal = unreal.load_asset(sample.TEXTURES["T_Crate_N"])
    assert normal.get_editor_property("compression_settings").name == "TC_NORMALMAP"
    assert normal.get_editor_property("srgb") is False
    wood = unreal.load_asset(sample.PM_WOOD)
    assert wood.get_editor_property("friction") == 0.6
    assert wood.get_editor_property("friction_combine_mode").name == "AVERAGE"
    master = unreal.load_asset(sample.MATS["M_Master"])
    graph, _ = sample.master_graph()
    assert [e.get_class().get_name() for e in master.get_editor_property("_expressions")] == \
        [e["class"] for e in graph["expressions"]]
    assert sorted(master.get_editor_property("_links")) == sorted(
        (src["expression"], _output(graph, src), dst["id"], pin)
        for dst in graph["expressions"] for pin, src in dst["inputs"].items())
    assert {k: v[0] for k, v in master.get_editor_property("_root").items()} == {
        "MP_BASE_COLOR": "MaterialExpressionMultiply_0", "MP_METALLIC": "MaterialExpressionConstant_0",
        "MP_ROUGHNESS": "MaterialExpressionScalarParameter_0",
        "MP_NORMAL": "MaterialExpressionTextureSampleParameter2D_1"}
    land = unreal.load_asset(sample.MATS["M_Landscape"])
    blend = next(e for e in land.get_editor_property("_expressions")
                 if e.get_class().get_name() == "MaterialExpressionLandscapeLayerBlend")
    layer = blend.get_editor_property("layers")[1]
    assert (str(layer.get_editor_property("layer_name")), layer.get_editor_property("blend_type").name) == \
        ("Dirt", "LB_WEIGHT_BLEND")
    crate = unreal.load_asset(sample.MATS["MI_Crate"])
    assert crate.get_editor_property("parent") is master
    assert crate.get_editor_property("_scalars") == {"Roughness": 0.8}
    assert crate.get_editor_property("_textures")["NormalTex"] is normal
    assert ("recompile_material", sample.MATS["M_Master"]) in unreal.CALLS


def _output(graph, link):
    source = next(e for e in graph["expressions"] if e["id"] == link["expression"])
    name = source["outputs"][link["output"]]
    return "" if source["outputs"] == ["Output"] else name


def test_build_sample_lays_out_what_the_synthetic_bundle_holds(project, tmp_path):
    build_sample.build(_assets(tmp_path))
    layout = _layout()
    placed = {a.get_path_name(): a for a in unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
              .get_all_level_actors()}
    assert set(placed) == set(layout), "every actor but the landscape, named as in the layout"
    refs = editor.References()
    for path, want in layout.items():
        actor = placed[path]
        got = editor.actor_record(actor, refs)
        assert (got.label, got.class_path, got.tags, got.parent) == \
            (want.label, want.class_path, want.tags, want.parent), path
        for field in ("translation", "rotation", "scale"):
            assert getattr(got.transform, field) == pytest.approx(getattr(want.transform, field)), path
        if want.blueprint:
            continue  # the Blueprint's components are its own (made by hand)
        for comp in want.components:
            read = editor.read_properties(_component(actor, comp), editor.table_for(_component(actor, comp)), refs)
            if comp.properties.get("instances"):
                read["instances"] = editor.component_record(_component(actor, comp), set(), refs) \
                    .properties["instances"]
            assert read == comp.properties, "%s.%s" % (path, comp.name)
    assert ("save_current_level",) in unreal.CALLS


def test_build_sample_keeps_a_hand_made_landscape_and_replaces_the_rest(project, tmp_path):
    unreal.set_level(sample.LEVEL)
    land = unreal.add_actor(unreal.Actor(sample.actor_path(sample.LANDSCAPE), "Landscape",
                                         "/Script/Landscape.Landscape"))
    stale = unreal.add_actor(unreal.Actor(sample.actor_path("Old_1"), "Old", "/Script/Engine.StaticMeshActor"))
    unreal.add_asset(unreal.World(sample.LEVEL))
    build_sample.build(_assets(tmp_path))
    actors = unreal.get_editor_subsystem(unreal.EditorActorSubsystem).get_all_level_actors()
    assert land in actors and stale not in actors
    assert ("load_level", sample.LEVEL.split(".")[0]) in unreal.CALLS


def test_build_sample_writes_the_landscape_maps_to_import_by_hand(project, tmp_path):
    out = tmp_path / "maps"
    build_sample.write_landscape_maps(str(out))
    height = (out / (sample.LANDSCAPE + ".height.r16")).read_bytes()
    assert len(height) == (sample.QUADS + 1) ** 2 * 2
    assert int.from_bytes(height[:2], "little") == sample.heights()[0][0]
    for name, rows in sample.landscape_layers():
        assert (out / ("%s.%s.weight.r8" % (sample.LANDSCAPE, name))).read_bytes() == \
            bytes(v for row in rows for v in row)


def test_build_sample_needs_the_hand_made_door_and_every_asset(project, tmp_path):
    assets = _assets(tmp_path)
    os.remove(os.path.join(assets, "SM_Orb.glb"))
    with pytest.raises(RuntimeError, match="SM_Orb.glb"):
        build_sample.build(assets)
    _engine_content()  # no BP_Door
    with pytest.raises(RuntimeError, match="README"):
        build_sample.build(_assets(tmp_path))


def test_layout_references_are_loaded_as_assets(project, tmp_path):
    build_sample.build(_assets(tmp_path))
    marker = next(a for a in unreal.get_editor_subsystem(unreal.EditorActorSubsystem).get_all_level_actors()
                  if a.get_actor_label() == "Marker_1")
    mesh = marker.get_editor_property("root_component").get_editor_property("static_mesh")
    assert paths.origin(mesh.get_path_name()) == "engine"
