"""Add real Blender/NLA animation to the EXISTING rig, without rebuilding geometry.
Usage: blender --background source/usagi_rigged.blend --python-exit-code 1 --python source/create_animations.py
"""
from pathlib import Path
import bpy
import json
import math
import shutil
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "source"
OUT = ROOT / "validation" / "animation"
OUT.mkdir(parents=True, exist_ok=True)
FPS = 30
scene = bpy.context.scene
scene.render.fps = FPS
scene.render.fps_base = 1
rig = next(obj for obj in scene.objects if obj.type == "ARMATURE")
meshes = [obj for obj in scene.objects if obj.type == "MESH"]
assert len(rig.data.bones) == 23
# Keep the last appearance-only source/export intact for reproducible rollback.
for path in [SOURCE / "usagi_rigged.blend", SOURCE / "usagi.blend", ROOT / "export" / "usagi.glb", ROOT / "export" / "usagi.vrm"]:
    backup = OUT / (path.stem + "-before-animation" + path.suffix)
    if not backup.exists():
        shutil.copy2(path, backup)
bpy.context.preferences.filepaths.save_version = 0
if bpy.context.object and bpy.context.object.mode != "OBJECT":
    bpy.ops.object.mode_set(mode="OBJECT")
ids = [rig] + [m.data.shape_keys for m in meshes if m.data.shape_keys]
for obj in ids:
    obj.animation_data_clear()
# Only replace animation-stage actions when this script is rerun.
for action in list(bpy.data.actions):
    if action.get("usagi_animation_stage"):
        bpy.data.actions.remove(action)

bones = rig.pose.bones
for bone in bones:
    bone.rotation_mode = "XYZ"

def reset():
    for bone in bones:
        bone.location = (0, 0, 0)
        bone.rotation_euler = (0, 0, 0)
        bone.scale = (1, 1, 1)
    for obj in meshes:
        if obj.data.shape_keys:
            for key in obj.data.shape_keys.key_blocks:
                key.value = 0

reset()
bpy.context.view_layer.update()

def floor_z():
    bpy.context.view_layer.update()
    dg = bpy.context.evaluated_depsgraph_get()
    result = float("inf")
    for obj in meshes:
        evaluated = obj.evaluated_get(dg)
        mat = evaluated.matrix_world
        result = min(result, min((mat @ v.co).z for v in evaluated.data.vertices))
    return result

REST_FLOOR = floor_z()

def pose(clip, t, duration):
    reset()
    phase = math.tau * t / duration
    breathing = math.sin(phase)
    bones["BodyRoot"].scale = (1 - 0.004 * breathing, 1 + 0.009 * breathing, 1 - 0.004 * breathing)
    bones["Head"].rotation_euler.y = math.sin(phase) * 0.025
    bones["Head"].rotation_euler.x = math.sin(phase) * 0.014
    for side, sign, delay in [("L", 1, 0), ("R", -1, 0.85)]:
        for i, level in enumerate(["Base", "Mid", "Tip"]):
            b = bones[f"Ear_{side}_{level}"]
            b.rotation_euler.x = math.sin(phase + delay) * (0.025 + i * 0.018)
            b.rotation_euler.z = sign * math.sin(phase + delay) * (0.018 + i * 0.012)
        bones[f"Arm_{side}"].rotation_euler.z = sign * math.sin(phase) * 0.045
    if clip == "EarWiggle":
        # Alternating envelopes make the left/right chains visibly independent.
        for side, sign, offset in [("L", 1, 0), ("R", -1, 0.23)]:
            q = max(0, min(1, (t - offset) / (duration - 0.23)))
            envelope = math.sin(math.pi * q) ** 2
            for i, level in enumerate(["Base", "Mid", "Tip"]):
                b = bones[f"Ear_{side}_{level}"]
                b.rotation_euler.x += math.sin(q * math.tau * 2.3 - i * 0.4) * envelope * (0.16 + i * 0.10)
                b.rotation_euler.z += sign * math.sin(q * math.tau * 1.8 - i * 0.3) * envelope * (0.10 + i * 0.07)
    elif clip == "Happy":
        hop = max(0, math.sin(math.pi * max(0, min(1, (t - 0.18) / 0.80))))
        anticipation = max(0, 1 - abs(t - 0.12) / 0.12)
        landing = max(0, 1 - abs(t - 1.03) / 0.13)
        squash = anticipation * 0.07 + landing * 0.05
        bones["BodyRoot"].scale = (1 + squash * 0.5, 1 - squash, 1 + squash * 0.5)
        bones["UsagiRoot"].location.y = 0.32 * hop
        for side, sign in [("L", 1), ("R", -1)]:
            bones[f"Arm_{side}"].rotation_euler.z = sign * -0.30 * hop
            bones[f"Leg_{side}"].rotation_euler.x = -0.08 * hop
            bones[f"Foot_{side}"].rotation_euler.x = 0.16 * hop
            for i, level in enumerate(["Base", "Mid", "Tip"]):
                bones[f"Ear_{side}_{level}"].rotation_euler.x = math.sin(t * 14 - i * 0.55) * hop * (0.10 + i * 0.08)
            keys = bpy.data.objects[f"Eye_{side}"].data.shape_keys.key_blocks
            keys["happy"].value = 0.9 * min(1, max(0, (duration - t) / 0.16))
        bpy.data.objects["Mouth"].data.shape_keys.key_blocks["happy"].value = 0.9 * min(1, max(0, (duration - t) / 0.16))
    elif clip == "Sleep":
        # Dozing upright instead of lying down. The old pose tilted the root 62
        # degrees forward, which put the face into the floor; a fully lying pose is
        # no better here because the window is 200x324 portrait and a 3.2 BU long
        # body either gets clipped or has to shrink to half size. A settled slump
        # keeps the face on camera, and the drooping ears, closed eyes and hanging
        # lip carry the state.
        bones["UsagiRoot"].rotation_euler.x = math.radians(6)
        bones["BodyRoot"].scale = (1.03, 0.935 + breathing * 0.012, 1.02)
        bones["Head"].rotation_euler.x = math.radians(9) + breathing * 0.010
        bones["Head"].rotation_euler.z = math.radians(7)
        for side, sign in [("L", 1), ("R", -1)]:
            bones[f"Arm_{side}"].rotation_euler.z = sign * 0.24
            for i, level in enumerate(["Base", "Mid", "Tip"]):
                b = bones[f"Ear_{side}_{level}"]
                b.rotation_euler.x = -0.20 - i * 0.16 + breathing * 0.012
                b.rotation_euler.z = sign * (0.26 + i * 0.22)
            bpy.data.objects[f"Eye_{side}"].data.shape_keys.key_blocks["sleepy"].value = 1
        bpy.data.objects["Mouth"].data.shape_keys.key_blocks["sleepy"].value = 1
    elif clip == "Blink":
        weight = math.sin(math.pi * t / duration) ** 2
        for side in ["L", "R"]:
            bpy.data.objects[f"Eye_{side}"].data.shape_keys.key_blocks["blink"].value = weight
    # Maintain the original floor for resting poses, and an explicit foot lift for Happy.
    target = REST_FLOOR + (0.32 * max(0, math.sin(math.pi * max(0, min(1, (t - 0.18) / 0.80))))) if clip == "Happy" else REST_FLOOR
    if clip != "Blink":
        bones["UsagiRoot"].location.y += target - floor_z()

CLIPS = {"Idle": 4.0, "Blink": 0.2, "EarWiggle": 1.2, "Happy": 1.4, "Sleep": 4.0}
actions_by_clip = {}

def finish_action(owner, clip):
    if not owner.animation_data or not owner.animation_data.action:
        return
    ad = owner.animation_data
    action = ad.action
    action.name = f"{clip}_{owner.name}"
    action["usagi_animation_stage"] = True
    action.use_fake_user = True
    slot = ad.action_slot
    track = ad.nla_tracks.new()
    track.name = clip
    strip = track.strips.new(clip, 1, action)
    if slot:
        strip.action_slot = slot
    strip.extrapolation = "NOTHING"
    strip.blend_type = "REPLACE"
    strip.use_auto_blend = False
    strip.blend_in = 0
    strip.blend_out = 0
    strip.use_animated_influence = False
    strip.influence = 1.0
    actions_by_clip.setdefault(clip, []).append({"owner": owner.name, "action": action.name,
                                                "frames": list(action.frame_range)})
    ad.action = None
    track.mute = True

for clip, duration in CLIPS.items():
    end = round(duration * FPS) + 1
    for frame in range(1, end + 1):
        # No other NLA track may influence a newly authored pose.
        scene.frame_set(frame)
        pose(clip, (frame - 1) / FPS, duration)
        if clip != "Blink":
            for bone in bones:
                for prop in ["location", "rotation_euler", "scale"]:
                    bone.keyframe_insert(data_path=prop, frame=frame, group=bone.name)
        face_objects = [bpy.data.objects[n] for n in ["Eye_L", "Eye_R", "Mouth"]]
        if clip in {"Blink", "Happy", "Sleep"}:
            for obj in face_objects:
                if clip == "Blink" and obj.name == "Mouth":
                    continue
                for key in obj.data.shape_keys.key_blocks:
                    if key.name != "Basis":
                        key.keyframe_insert(data_path="value", frame=frame)
    for owner in ids:
        finish_action(owner, clip)

# Export actions directly and merge them using matching NLA track names.
# Blender 5.3 NLA_TRACKS sampling flattened Key tracks; ACTIONS preserves them.
# Muting tracks also keeps initial mesh.weights/rest bounds neutral.
scene.frame_set(1)
for owner in ids:
    if owner.animation_data:
        owner.animation_data.use_nla = True
        for track in owner.animation_data.nla_tracks:
            track.mute = True
reset()
bpy.context.view_layer.update()
bpy.ops.object.select_all(action="DESELECT")
for obj in [rig, *meshes]:
    obj.select_set(True)
bpy.context.view_layer.objects.active = rig
rig["animation_version"] = "2.1.0"
props = bpy.ops.export_scene.gltf.get_rna_type().properties
settings = dict(filepath=str(ROOT / "export" / "usagi.glb"), export_format="GLB", use_selection=True,
                export_animations=True, export_animation_mode="ACTIONS", export_skins=True,
                export_morph=True, export_morph_normal=False, export_morph_tangent=False,
                export_cameras=False, export_lights=False, export_yup=True, export_extras=True,
                export_def_bones=True, export_apply=False, export_frame_range=False,
                export_force_sampling=True, export_merge_animation="NLA_TRACK", export_anim_slide_to_zero=True)
bpy.ops.export_scene.gltf(**settings)

# Ready-to-play Idle, plus an embedded, opt-in UI to synchronize all five
# body/face previews without depending on Blender's Key NLA evaluation.
import importlib.util
spec = importlib.util.spec_from_file_location("usagi_animation_controls", SOURCE / "animation_controls.py")
controls = importlib.util.module_from_spec(spec)
spec.loader.exec_module(controls)
controls.register()
text = bpy.data.texts.get("Usagi Animation Controls.py") or bpy.data.texts.new("Usagi Animation Controls.py")
text.clear()
text.write((SOURCE / "animation_controls.py").read_text(encoding="utf-8"))
text.use_module = False
rig.show_in_front = True
scene["animation_instructions"] = "Space plays Idle. For all five previews: Text Editor > Usagi Animation Controls.py > Run Script (Alt-P); then View3D Sidebar (N) > Usagi. No auto-execute required."
for name in ["usagi_rigged.blend", "usagi.blend"]:
    bpy.ops.wm.save_as_mainfile(filepath=str(SOURCE / name))
report = {"version": "2.1.0", "fps": FPS, "sourceRig": rig.name, "restFloor": REST_FLOOR,
          "geometryRebuilt": False, "clips": [{"name": n, "duration": d, "loop": n in {"Idle", "Sleep"},
          "actions": actions_by_clip[n]} for n, d in CLIPS.items()]}
(OUT / "blender-animation.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
print("USAGI_ANIMATIONS_EXPORTED", json.dumps(report, ensure_ascii=False))
