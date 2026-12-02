"""Inspect the existing .blend rig without rebuilding or modifying the source.
Usage: blender --background source/usagi_rigged.blend --python source/inspect_rig.py
"""
from pathlib import Path
import bpy
import json
import math
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "validation" / "rigging"
OUT.mkdir(parents=True, exist_ok=True)
scene = bpy.context.scene
armatures = [obj for obj in scene.objects if obj.type == "ARMATURE"]
assert len(armatures) == 1, f"Expected one armature, got {len(armatures)}"
rig = armatures[0]
meshes = [obj for obj in scene.objects if obj.type == "MESH"]
report = {
    "source": bpy.data.filepath,
    "blender": bpy.app.version_string,
    "armature": rig.name,
    "boneCount": len(rig.data.bones),
    "bones": [{"name": b.name, "parent": b.parent.name if b.parent else None,
               "deform": b.use_deform} for b in rig.data.bones],
    "actionsBeforeAnimationStage": [a.name for a in bpy.data.actions],
    "meshes": [], "poseTests": [],
}
for obj in meshes:
    modifiers = [m for m in obj.modifiers if m.type == "ARMATURE"]
    groups = {g.index: g.name for g in obj.vertex_groups}
    totals, weighted_bones = [], set()
    unweighted = 0
    for v in obj.data.vertices:
        influences = [(groups[g.group], g.weight) for g in v.groups
                      if groups[g.group] in rig.data.bones and g.weight > 1e-6]
        total = sum(w for _, w in influences)
        totals.append(total)
        if total < 1e-6:
            unweighted += 1
        weighted_bones.update(n for n, _ in influences)
    item = {"name": obj.name, "vertices": len(obj.data.vertices),
            "parent": obj.parent.name if obj.parent else None,
            "armatureModifiers": [{"name": m.name, "target": m.object.name if m.object else None,
                                    "viewport": m.show_viewport, "render": m.show_render} for m in modifiers],
            "unweightedVertices": unweighted,
            "weightSumRange": [min(totals), max(totals)],
            "weightedBones": sorted(weighted_bones),
            "shapeKeys": [k.name for k in obj.data.shape_keys.key_blocks] if obj.data.shape_keys else []}
    report["meshes"].append(item)
    assert any(m.object == rig and m.show_viewport and m.show_render for m in modifiers), obj.name
    assert unweighted == 0 and max(abs(t - 1) for t in totals) < 1e-4, item

# Evaluate actual Armature-modified vertices, not just the existence of groups.
if rig.animation_data:
    rig.animation_data.action = None
    for track in rig.animation_data.nla_tracks:
        track.mute = True
for obj in meshes:
    if obj.data.shape_keys:
        for key in obj.data.shape_keys.key_blocks:
            key.value = 0
for bone in rig.pose.bones:
    bone.rotation_mode = "XYZ"
    bone.matrix_basis.identity()
bpy.context.view_layer.update()

def snapshot(obj):
    bpy.context.view_layer.update()
    dg = bpy.context.evaluated_depsgraph_get()
    evaluated = obj.evaluated_get(dg)
    return [evaluated.matrix_world @ v.co for v in evaluated.data.vertices]

baseline = {obj.name: snapshot(obj) for obj in meshes}

def max_delta(obj):
    return max((a - b).length for a, b in zip(snapshot(obj), baseline[obj.name]))

for side in ["L", "R"]:
    bone = rig.pose.bones[f"Ear_{side}_Mid"]
    bone.rotation_euler.x = math.radians(30)
    moved = max_delta(bpy.data.objects[f"Ear_{side}"])
    other = "R" if side == "L" else "L"
    unmoved = max_delta(bpy.data.objects[f"Ear_{other}"])
    result = {"name": f"independent-ear-{side}", "rotatedBone": bone.name,
              "degrees": 30, "earMaxDisplacement": moved,
              "oppositeEarMaxDisplacement": unmoved,
              "passed": moved > 0.08 and unmoved < 1e-5}
    assert result["passed"], result
    report["poseTests"].append(result)
    bone.rotation_euler.x = 0

rig.pose.bones["BodyRoot"].location.y = 0.10
moved = max_delta(bpy.data.objects["UsagiBody"])
report["poseTests"].append({"name": "body-root-skin-deformation", "maxDisplacement": moved,
                            "passed": moved > 0.09})
assert moved > 0.09
rig.pose.bones["BodyRoot"].location.y = 0
for side in ["L", "R"]:
    bone = rig.pose.bones[f"Foot_{side}"]
    bone.rotation_euler.x = math.radians(20)
    moved = max_delta(bpy.data.objects["UsagiBody"])
    report["poseTests"].append({"name": f"foot-{side}-skin-deformation", "maxDisplacement": moved,
                                "passed": moved > 0.01})
    assert moved > 0.01
    bone.rotation_euler.x = 0

assert report["boneCount"] == 23
report["passed"] = True
(OUT / "rig-audit.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
# Save a separate demonstration copy, never overwrite the user's rigged source.
rig.pose.bones["Ear_L_Mid"].rotation_euler.x = math.radians(30)
rig.pose.bones["Ear_R_Base"].rotation_euler.z = math.radians(-12)
for obj in bpy.context.selected_objects:
    obj.select_set(False)
rig.select_set(True)
bpy.context.view_layer.objects.active = rig
rig.show_in_front = True
rig.data.display_type = "OCTAHEDRAL"
bpy.ops.object.mode_set(mode="POSE")
bpy.ops.pose.select_all(action="SELECT")
rig.data.bones.active = rig.data.bones["Ear_L_Mid"]
bpy.ops.wm.save_as_mainfile(filepath=str(OUT / "rig-pose-proof.blend"))
print(json.dumps({"passed": True, "armature": rig.name, "bones": report["boneCount"],
                  "meshes": len(meshes), "poseTests": report["poseTests"]}, ensure_ascii=False))
