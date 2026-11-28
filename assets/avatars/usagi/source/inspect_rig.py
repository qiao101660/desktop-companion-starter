"""V0.2 / Day 1 rig audit: prove the existing rig actually deforms the meshes.

This does not rebuild anything. It opens the rigged .blend, evaluates the *actual*
Armature-modified vertices (not the mere existence of vertex groups) and answers the
Day 1 question: can one ear be rotated and seen bending while everything else stays
put?

Usage: blender --background source/usagi_rigged.blend --python-exit-code 1 \
          --python source/inspect_rig.py
Writes validation/rigging/rig-audit.json and a separate pose-proof copy.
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
    "meshes": [], "poseTests": [], "warnings": [],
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

# Rest pose: mute animation, zero morphs, identity pose, so every later measurement
# is an offset from the bind pose rather than from a stacked one.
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

# Vertices that are dominated by one bone, used to prove per-limb control.
def dominated_indices(obj, bone_name, thresholds=(0.5, 0.3, 0.15, 0.05)):
    """Vertices mostly owned by one bone; the threshold is relaxed until the set is
    non-empty because several limbs share weight with the body."""
    index = next(g.index for g in obj.vertex_groups if g.name == bone_name)
    for threshold in thresholds:
        picked = []
        for vertex in obj.data.vertices:
            for group in vertex.groups:
                if group.group == index and group.weight >= threshold:
                    picked.append(vertex.index)
                    break
        if picked:
            return picked, threshold
    return [], None


def snapshot(obj):
    bpy.context.view_layer.update()
    dg = bpy.context.evaluated_depsgraph_get()
    evaluated = obj.evaluated_get(dg)
    return [evaluated.matrix_world @ v.co for v in evaluated.data.vertices]


baseline = {obj.name: snapshot(obj) for obj in meshes}
body_left_arm, arm_threshold = dominated_indices(bpy.data.objects["UsagiBody"], "Arm_L")
body_right_arm, _ = dominated_indices(bpy.data.objects["UsagiBody"], "Arm_R")
body_left_foot, foot_threshold = dominated_indices(bpy.data.objects["UsagiBody"], "Foot_L")
body_right_foot, _ = dominated_indices(bpy.data.objects["UsagiBody"], "Foot_R")
report["vertexSets"] = {"armLeftVertices": len(body_left_arm), "armRightVertices": len(body_right_arm),
                        "footLeftVertices": len(body_left_foot), "footRightVertices": len(body_right_foot),
                        "armThreshold": arm_threshold, "footThreshold": foot_threshold}


def max_delta(obj, indices=None):
    current = snapshot(obj)
    base = baseline[obj.name]
    picked = list(indices) if indices is not None else list(range(len(base)))
    if not picked:
        return 0.0
    return max((current[i] - base[i]).length for i in picked)


def max_delta_all():
    return max(max_delta(obj) for obj in meshes)


def reset_pose():
    for bone in rig.pose.bones:
        bone.matrix_basis.identity()
    bpy.context.view_layer.update()


# ---------------------------------------------------------------- pose tests
FACE_PARTS = ["Eye_L", "Eye_R", "Brow_L", "Brow_R", "Blush_L", "Blush_R", "Mouth", "MouthInner",
              "Cheek_L_1", "Cheek_L_2", "Cheek_L_3", "Cheek_L_4", "Cheek_R_1", "Cheek_R_2", "Cheek_R_3", "Cheek_R_4"]

for side in ["L", "R"]:
    other = "R" if side == "L" else "L"
    bone = rig.pose.bones[f"Ear_{side}_Mid"]
    bone.rotation_euler.x = math.radians(30)
    ear_moved = max_delta(bpy.data.objects[f"Ear_{side}"])
    inner_moved = max_delta(bpy.data.objects[f"InnerEar_{side}"])
    opposite_ear = max_delta(bpy.data.objects[f"Ear_{other}"])
    opposite_inner = max_delta(bpy.data.objects[f"InnerEar_{other}"])
    face_moved = {name: max_delta(bpy.data.objects[name]) for name in FACE_PARTS}
    body_moved = max_delta(bpy.data.objects["UsagiBody"])
    result = {
        "name": f"independent-ear-{side}",
        "rotatedBone": bone.name,
        "degrees": 30,
        "earMaxDisplacement": round(ear_moved, 6),
        "innerEarMaxDisplacement": round(inner_moved, 6),
        "oppositeEarMaxDisplacement": round(opposite_ear, 8),
        "oppositeInnerEarMaxDisplacement": round(opposite_inner, 8),
        "faceMaxDisplacement": {name: round(value, 8) for name, value in face_moved.items()},
        "bodyMaxDisplacement": round(body_moved, 8),
        "passed": (ear_moved > 0.08 and inner_moved > 0.05
                   and opposite_ear < 1e-5 and opposite_inner < 1e-5
                   and max(face_moved.values()) < 1e-5 and body_moved < 1e-5),
    }
    # The inner ear is the acceptance detail the plan calls out explicitly.
    assert result["passed"], result
    report["poseTests"].append(result)
    reset_pose()

rig.pose.bones["BodyRoot"].location.y = 0.10
moved = max_delta(bpy.data.objects["UsagiBody"])
report["poseTests"].append({"name": "body-root-skin-deformation", "maxDisplacement": round(moved, 6),
                            "passed": moved > 0.09})
assert moved > 0.09
reset_pose()

for side in ["L", "R"]:
    bone = rig.pose.bones[f"Foot_{side}"]
    bone.rotation_euler.x = math.radians(20)
    own = max_delta(bpy.data.objects["UsagiBody"], body_left_foot if side == "L" else body_right_foot)
    other_side = max_delta(bpy.data.objects["UsagiBody"], body_right_foot if side == "L" else body_left_foot)
    result = {"name": f"foot-{side}-skin-deformation", "ownFootDisplacement": round(own, 6),
              "otherFootDisplacement": round(other_side, 8), "passed": own > 0.01 and other_side < 1e-5}
    report["poseTests"].append(result)
    assert result["passed"], result
    reset_pose()

for side in ["L", "R"]:
    bone = rig.pose.bones[f"Arm_{side}"]
    bone.rotation_euler.z = math.radians(20)
    own = max_delta(bpy.data.objects["UsagiBody"], body_left_arm if side == "L" else body_right_arm)
    other_side = max_delta(bpy.data.objects["UsagiBody"], body_right_arm if side == "L" else body_left_arm)
    result = {"name": f"arm-{side}-skin-deformation", "ownArmDisplacement": round(own, 6),
              "otherArmDisplacement": round(other_side, 8), "passed": own > 0.005 and other_side < 1e-5}
    report["poseTests"].append(result)
    assert result["passed"], result
    reset_pose()

# Morph targets must be independent per mesh: blinking must not move the mouth.
def set_morph(obj_name, key, value):
    obj = bpy.data.objects[obj_name]
    if obj.data.shape_keys and key in obj.data.shape_keys.key_blocks:
        obj.data.shape_keys.key_blocks[key].value = value
        return True
    return False


def clear_morphs():
    for obj in meshes:
        if obj.data.shape_keys:
            for key in obj.data.shape_keys.key_blocks:
                key.value = 0
    bpy.context.view_layer.update()


clear_morphs()
set_morph("Eye_L", "blink", 1.0)
eye_delta = max_delta(bpy.data.objects["Eye_L"])
other_eye = max_delta(bpy.data.objects["Eye_R"])
mouth_delta = max_delta(bpy.data.objects["Mouth"])
body_delta = max_delta(bpy.data.objects["UsagiBody"])
result = {"name": "morph-eye-blink-isolated", "eyeDelta": round(eye_delta, 6),
          "otherEyeDelta": round(other_eye, 8), "mouthDelta": round(mouth_delta, 8),
          "bodyDelta": round(body_delta, 8),
          "passed": eye_delta > 0.01 and other_eye < 1e-6 and mouth_delta < 1e-6 and body_delta < 1e-6}
report["poseTests"].append(result)
assert result["passed"], result
clear_morphs()

set_morph("Mouth", "aa", 1.0)
mouth_delta = max_delta(bpy.data.objects["Mouth"])
inner_delta = max_delta(bpy.data.objects["MouthInner"])
eye_delta = max_delta(bpy.data.objects["Eye_L"])
result = {"name": "morph-mouth-aa-isolated", "mouthDelta": round(mouth_delta, 6),
          "mouthInnerDelta": round(inner_delta, 8), "eyeDelta": round(eye_delta, 8),
          "passed": mouth_delta > 0.005 and eye_delta < 1e-6}
report["poseTests"].append(result)
assert result["passed"], result
if inner_delta < 1e-6:
    report["warnings"].append({
        "warning": "MouthInner 没有形态键，张嘴时它不会跟着 Mouth 变形",
        "detail": "MouthInner 用于透出唇内浅色，形状键只有 Mouth 有；V0.4 嘴型驱动前需要给 "
                  "MouthInner 同步 aa/oh 等形态键，或把两者合并成一个网格。",
        "mouthInnerShapeKeys": bpy.data.objects["MouthInner"].data.shape_keys.key_blocks.keys()
        if bpy.data.objects["MouthInner"].data.shape_keys else [],
    })
clear_morphs()

assert report["boneCount"] == 23
report["passed"] = True
(OUT / "rig-audit.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")

# Pose-proof copy for the screenshot; never overwrite the user's rigged source.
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
                  "meshes": len(meshes), "poseTests": report["poseTests"],
                  "warnings": report["warnings"]}, ensure_ascii=False))
