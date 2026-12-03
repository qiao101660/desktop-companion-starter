"""Read-only: dump which rig bones each action actually keys, and the value
amplitude per fcurve (Blender 5.x layered-action / channelbag aware).
"""
import bpy
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-final.blend"))


def all_fcurves(action):
    """Collect fcurves from layered actions (5.x) with a legacy fallback."""
    fcs = []
    if hasattr(action, "fcurves"):
        fcs.extend(list(action.fcurves))
        return fcs
    for layer in getattr(action, "layers", []):
        for strip in getattr(layer, "strips", []):
            bags = getattr(strip, "channelbags", None)
            if bags is None:
                continue
            for bag in bags:
                fcs.extend(list(bag.fcurves))
    return fcs


RIG_ACTIONS = ["Idle_UsagiRig", "EarWiggle_UsagiRig", "Happy_UsagiRig", "Sleep_UsagiRig"]

print("--- shape key actions ---")
for a in bpy.data.actions:
    if "_Key" in a.name:
        fcs = all_fcurves(a)
        info = {}
        for fc in fcs:
            vals = [kp.co[1] for kp in fc.keyframe_points]
            if vals:
                info[fc.data_path] = round(max(vals) - min(vals), 4)
        print(f"  {a.name}: fcurves={len(fcs)} amp={info}")

print("--- rig actions: keyed bones + amplitude ---")
for an in RIG_ACTIONS:
    a = bpy.data.actions.get(an)
    if not a:
        print(f"  MISSING {an}")
        continue
    fcs = all_fcurves(a)
    bones = {}
    for fc in fcs:
        if 'pose.bones["' not in fc.data_path:
            continue
        name = fc.data_path.split('pose.bones["')[1].split('"]')[0]
        prop = fc.data_path.rsplit(".", 1)[-1]
        vals = [kp.co[1] for kp in fc.keyframe_points]
        if not vals:
            continue
        amp = max(vals) - min(vals)
        rec = bones.setdefault(name, {"props": set(), "amp": 0.0})
        rec["props"].add(prop)
        rec["amp"] = max(rec["amp"], amp)
    moving = {k: v for k, v in bones.items() if v["amp"] > 1e-6}
    flat = {k: v for k, v in bones.items() if v["amp"] <= 1e-6}
    print(f"  [{an}] fcurves={len(fcs)} keyed_bones={len(bones)} "
          f"animated={len(moving)} flat={len(flat)}")
    for k in sorted(moving, key=lambda x: -bones[x]["amp"]):
        print(f"      {k:14s} amp={bones[k]['amp']:.5f} props={sorted(bones[k]['props'])}")
    if flat:
        print(f"      (keyed but flat): {sorted(flat)}")
    feet = [k for k in bones if any(t in k.lower() for t in ("foot", "ankle", "toe", "leg"))]
    arms = [k for k in bones if any(t in k.lower() for t in ("arm", "hand", "shoulder"))]
    print(f"      foot/leg bones keyed: {sorted(feet) or 'NONE'}")
    print(f"      arm bones keyed:      {sorted(arms) or 'NONE'}")

rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
print("[all 23 bone names]", [b.name for b in rig.data.bones])
print("BONE_DUMP_DONE")
