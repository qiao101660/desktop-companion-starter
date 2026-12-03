"""Decisive A/B/C test: which combination makes NLA pose actually evaluate,
and does PoseBone.head track it (vs PoseBone.matrix).

Variant A: animation_data.action = None, solo one track
Variant B: active action left untouched (as in the file), solo one track
Variant C: action = None, solo track, read pb.matrix.translation instead of pb.head
"""
import bpy
import numpy as np
from pathlib import Path
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-final.blend"))
scene = bpy.context.scene
rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
ad = rig.animation_data
BONE = "Ear_L_Tip"


def sample(use_eval=True, use_matrix=False):
    dg = bpy.context.evaluated_depsgraph_get()
    src = rig.evaluated_get(dg) if use_eval else rig
    pb = src.pose.bones[BONE]
    v = pb.matrix.translation if use_matrix else pb.head
    return tuple(round(x, 5) for x in (src.matrix_world @ v))


def run(label, clear_action, use_eval=True, use_matrix=False):
    if clear_action:
        ad.action = None
    for t in ad.nla_tracks:
        t.mute = t.name != "EarWiggle"
    a = sample(use_eval, use_matrix)
    scene.frame_set(19)
    b = sample(use_eval, use_matrix)
    scene.frame_set(1)
    c = sample(use_eval, use_matrix)
    moved = a != b
    print(f"{label}: f1={a} f19={b} f1again={c} MOVED={moved}")
    return moved


print("active action now:", ad.action.name if ad.action else None)
run("A eval+head, action=None      ", True, True, False)
run("A2 eval+matrix, action=None   ", True, True, True)
run("A3 orig+head, action=None     ", True, False, False)
run("B  eval+head, action kept     ", False, True, False)
run("B2 eval+matrix, action kept   ", False, True, True)
print("active action after:", ad.action.name if ad.action else None)

# Does the track's own action evaluate if assigned as the active action?
ad.action = bpy.data.actions.get("EarWiggle_UsagiRig")
for t in ad.nla_tracks:
    t.mute = True
a = sample(True, True)
scene.frame_set(19)
b = sample(True, True)
print(f"C  active=EarWiggle, tracks muted: f1={a} f19={b} MOVED={a != b}")
print("NLA_PROBE_DONE")
