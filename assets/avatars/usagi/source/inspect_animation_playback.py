"""Numerically verify actual Blender actions on the existing weighted meshes."""
from pathlib import Path
import bpy
import importlib.util
import json
import math

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("usagi_controls", ROOT / "source" / "animation_controls.py")
controls = importlib.util.module_from_spec(spec)
spec.loader.exec_module(controls)
rig = bpy.data.objects["UsagiRig"]
body = bpy.data.objects["UsagiBody"]
meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
foot_indices = {}
for side in ["L", "R"]:
    index = body.vertex_groups[f"Foot_{side}"].index
    foot_indices[side] = [v.index for v in body.data.vertices if any(g.group == index and g.weight > .5 for g in v.groups)]

samples = {}
checks = []
def check(name, passed, detail=None):
    checks.append({"name": name, "passed": bool(passed), "detail": detail})

def sample(clip, frame):
    bpy.context.scene.frame_set(frame)
    bpy.context.view_layer.update()
    dg = bpy.context.evaluated_depsgraph_get()
    points = []
    for obj in meshes:
        evaluated = obj.evaluated_get(dg)
        points.extend(evaluated.matrix_world @ vertex.co for vertex in evaluated.data.vertices)
    low = [min(p[axis] for p in points) for axis in range(3)]
    high = [max(p[axis] for p in points) for axis in range(3)]
    evaluated_body = body.evaluated_get(dg)
    item = {"clip": clip, "frame": frame, "bounds": [low, high],
            "height": high[2] - low[2], "depth": high[1] - low[1], "floor": low[2],
            "feetFloor": {side: min((evaluated_body.matrix_world @ evaluated_body.data.vertices[i].co).z for i in indices) for side, indices in foot_indices.items()},
            "rootRotationX": rig.pose.bones["UsagiRoot"].rotation_euler.x,
            "rootRotationY": rig.pose.bones["UsagiRoot"].rotation_euler.y,
            "rootRotationZ": rig.pose.bones["UsagiRoot"].rotation_euler.z,
            "width": high[0] - low[0],
            "ears": {bone: list(rig.pose.bones[bone].rotation_euler) for bone in ["Ear_L_Base", "Ear_L_Mid", "Ear_L_Tip", "Ear_R_Base", "Ear_R_Mid", "Ear_R_Tip"]},
            "face": {name: {key.name: key.value for key in bpy.data.objects[name].data.shape_keys.key_blocks} for name in ["Eye_L", "Eye_R", "Mouth"]}}
    samples[f"{clip}:{frame}"] = item
    return item

for clip, frames in {"Idle": [1, 31, 121], "Blink": [1, 4, 7], "EarWiggle": [1, 12, 25], "Happy": [1, 18, 43], "Sleep": [1, 31, 121]}.items():
    controls.activate_clip(clip)
    for frame in frames:
        sample(clip, frame)

rest = samples["Idle:1"]
check("existing-rig-23-bones", len(rig.data.bones) == 23)
for side in ["L", "R"]:
    eye = f"Eye_{side}"
    check(f"blink-real-peak:{side}", samples["Blink:4"]["face"][eye]["blink"] >= .99)
    check(f"blink-restored:{side}", samples["Blink:7"]["face"][eye]["blink"] < .01)
    lift = samples["Happy:18"]["feetFloor"][side] - rest["floor"]
    check(f"happy-skinned-foot-clears-ground:{side}", lift > .29, lift)
    check(f"happy-expression:{side}", samples["Happy:18"]["face"][eye]["happy"] >= .85)
    check(f"happy-expression-released:{side}", samples["Happy:43"]["face"][eye]["happy"] < .01)
    check(f"sleep-expression:{side}", samples["Sleep:31"]["face"][eye]["sleepy"] >= .99)
    ear = f"Ear_{side}_Tip"
    change = max(abs(a - b) for frame in [12, 25] for a, b in zip(samples["EarWiggle:1"]["ears"][ear], samples[f"EarWiggle:{frame}"]["ears"][ear]))
    check(f"ear-tip-authored-motion:{side}", change > .05, change)
    check(f"sleep-ear-tip-fold:{side}", abs(samples["Sleep:31"]["ears"][ear][0]) > .3)
check("left-right-ear-chains-independent", samples["EarWiggle:12"]["ears"]["Ear_L_Mid"] != samples["EarWiggle:12"]["ears"]["Ear_R_Mid"])
height_ratio = samples["Sleep:31"]["height"] / rest["height"]

# Dozing upright: a small forward settle, not the old 62 degree face-plant.
check("sleep-not-face-down", abs(samples["Sleep:31"]["rootRotationX"]) < math.radians(15),
      samples["Sleep:31"]["rootRotationX"])
check("sleep-upright", abs(samples["Sleep:31"]["rootRotationZ"]) < math.radians(12),
      samples["Sleep:31"]["rootRotationZ"])
check("sleep-body-settles", 0.82 < height_ratio < 0.96, height_ratio)
check("sleep-width-unchanged", abs(samples["Sleep:31"]["width"] - rest["width"]) < rest["width"] * 0.12,
      [samples["Sleep:31"]["width"], rest["width"]])
for name in ["Idle:31", "Idle:121", "Happy:1", "Happy:43", "Sleep:1", "Sleep:31", "Sleep:121"]:
    error = abs(samples[name]["floor"] - rest["floor"])
    check(f"ground-contact:{name}", error < .0001, error)
controls.activate_clip("Idle")
report = {"passed": all(c["passed"] for c in checks), "checks": checks, "samples": samples,
          "previewMethod": "Synchronized active actions; original rig and weighted meshes, no replacement geometry"}
(ROOT / "validation" / "animation" / "blender-playback.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
print(json.dumps({"passed": report["passed"], "checks": len(checks), "failures": [c for c in checks if not c["passed"]], "sleepHeightRatio": height_ratio}, ensure_ascii=False))
if not report["passed"]:
    raise RuntimeError("Blender animation playback checks failed")
