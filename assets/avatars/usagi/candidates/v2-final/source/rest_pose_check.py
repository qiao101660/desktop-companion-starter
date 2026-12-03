"""Establish an EXPLICIT rest pose (identity on every pose bone) and explain the
large Sleep deviation: which bones carry it, and by how much.

Clearing animation_data.action does not reset pose bone values, so the earlier
"rest" reference may have inherited the file's saved pose. This script resets
every pose bone to identity, measures true rest, then reports per-bone
displacement vs true rest for each clip at its peak frame.
"""
import bpy
import json
import numpy as np
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-final.blend"))
scene = bpy.context.scene
rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
body = bpy.data.objects["UsagiBody"]
ad = rig.animation_data

# Snapshot whatever the file was saved with, before we touch it.
dg = bpy.context.evaluated_depsgraph_get()
saved = {}
for pb in rig.evaluated_get(dg).pose.bones:
    saved[pb.name] = np.array(rig.matrix_world @ pb.head)
print("file-saved pose Ear_L_Tip:", {k: round(float(v), 5)
                                     for k, v in zip("xyz", saved["Ear_L_Tip"])})


def reset_pose():
    for pb in rig.pose.bones:
        pb.location = (0.0, 0.0, 0.0)
        pb.scale = (1.0, 1.0, 1.0)
        if pb.rotation_mode == "QUATERNION":
            pb.rotation_quaternion = (1.0, 0.0, 0.0, 0.0)
        elif pb.rotation_mode == "AXIS_ANGLE":
            pb.rotation_axis_angle = (0.0, 0.0, 1.0, 0.0)
        else:
            pb.rotation_euler = (0.0, 0.0, 0.0)
    bpy.context.view_layer.update()


def heads():
    d = bpy.context.evaluated_depsgraph_get()
    ob = rig.evaluated_get(d)
    return {pb.name: np.array(ob.matrix_world @ pb.head) for pb in ob.pose.bones}


def mesh_min_z():
    d = bpy.context.evaluated_depsgraph_get()
    ob = body.evaluated_get(d)
    me = ob.to_mesh()
    n = len(me.vertices)
    co = np.empty(n * 3)
    me.vertices.foreach_get("co", co)
    mw = np.array(ob.matrix_world)
    w = co.reshape(n, 3) @ mw[:3, :3].T + mw[:3, 3]
    ob.to_mesh_clear()
    return float(w[:, 2].min())


ad.action = None
for t in ad.nla_tracks:
    t.mute = True
reset_pose()
true_rest = heads()
true_min_z = mesh_min_z()
print(f"TRUE REST (identity pose) min_z={true_min_z:.5f}")
print("  Ear_L_Tip:", {k: round(float(v), 5) for k, v in zip("xyz", true_rest["Ear_L_Tip"])})

# How far is the file's saved pose from true rest?
saved_dev = {n: float(np.linalg.norm(saved[n] - true_rest[n])) for n in true_rest}
top_saved = sorted(saved_dev.items(), key=lambda kv: -kv[1])[:5]
print("  saved-vs-true-rest top:", {k: round(v, 5) for k, v in top_saved},
      "total", round(float(np.linalg.norm(list(saved_dev.values()))), 5))

CLIPS = {"Idle": ("Idle_UsagiRig", 87), "EarWiggle": ("EarWiggle_UsagiRig", 18),
         "Happy": ("Happy_UsagiRig", 18), "Sleep": ("Sleep_UsagiRig", 31)}
for clip, (an, pf) in CLIPS.items():
    act = bpy.data.actions.get(an)
    if act is None:
        print(f"[{clip}] missing {an}")
        continue
    ad.action = act
    scene.frame_set(pf)
    h = heads()
    dev = {n: float(np.linalg.norm(h[n] - true_rest[n])) for n in true_rest}
    total = float(np.linalg.norm(list(dev.values())))
    top = sorted(dev.items(), key=lambda kv: -kv[1])[:6]
    print(f"[{clip}] f{pf} total_dev_vs_true_rest={total:.5f} min_z={mesh_min_z():.5f}")
    print("    top:", {k: round(v, 4) for k, v in top})
    # rotation magnitude of the biggest mover
    big = top[0][0]
    pb = rig.pose.bones[big]
    if pb.rotation_mode == "QUATERNION":
        q = pb.rotation_quaternion
        import math
        ang = math.degrees(2 * math.acos(min(1.0, abs(q.w))))
        print(f"    {big} rot=quat angle={ang:.2f}deg scale={tuple(round(s,3) for s in pb.scale)} "
              f"loc={tuple(round(l,3) for l in pb.location)}")
    else:
        import math
        print(f"    {big} rot_euler_deg={tuple(round(math.degrees(a),2) for a in pb.rotation_euler)} "
              f"scale={tuple(round(s,3) for s in pb.scale)} "
              f"loc={tuple(round(l,3) for l in pb.location)} mode={pb.rotation_mode}")
print("REST_CHECK_DONE")
