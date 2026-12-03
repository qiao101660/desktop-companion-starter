"""Close-up proof for arms/feet during the two extreme poses, plus absolute
bone rotations for the Sleep hold pose.

Renders:
  closeup-Happy-arms.png  - arms/feet during the airborne hop (f18)
  closeup-Happy-feet.png  - feet underside during the hop
  closeup-Sleep-contact.png - body/arm/ear contact region while lying down (f31)
"""
import bpy
import math
import numpy as np
from pathlib import Path
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "validation" / "acceptance"
OUT.mkdir(parents=True, exist_ok=True)

bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-final.blend"))
scene = bpy.context.scene
rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
body = bpy.data.objects["UsagiBody"]
cam = bpy.data.objects["UsagiPreviewCamera"]
ad = rig.animation_data
ad.action = None
for t in ad.nla_tracks:
    t.mute = True


def world_bounds(obj):
    d = bpy.context.evaluated_depsgraph_get()
    ob = obj.evaluated_get(d)
    me = ob.to_mesh()
    n = len(me.vertices)
    co = np.empty(n * 3)
    me.vertices.foreach_get("co", co)
    mw = np.array(ob.matrix_world)
    w = co.reshape(n, 3) @ mw[:3, :3].T + mw[:3, 3]
    ob.to_mesh_clear()
    return w.min(axis=0), w.max(axis=0)


def aim(loc, target):
    cam.location = loc
    cam.rotation_euler = (Vector(target) - Vector(loc)).to_track_quat("-Z", "Y").to_euler()


def shoot(path, res, samples):
    scene.render.resolution_x, scene.render.resolution_y = res
    scene.render.film_transparent = False
    scene.render.image_settings.file_format = "PNG"
    scene.cycles.samples = samples
    scene.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)
    print("SHOT", Path(path).name)


CASES = [
    ("Happy", "Happy_UsagiRig", 18),
    ("Sleep", "Sleep_UsagiRig", 31),
]
for clip, an, f in CASES:
    act = bpy.data.actions.get(an)
    if not act:
        print("missing", an)
        continue
    ad.action = act
    scene.frame_set(f)
    lo, hi = world_bounds(body)
    print(f"[{clip}] f{f} bbox min={np.round(lo,4)} max={np.round(hi,4)}")
    # absolute local rotations of the structural bones
    for bn in ("UsagiRoot", "BodyRoot", "Chest", "Neck", "Head", "Arm_L", "Arm_R",
               "Foot_L", "Foot_R"):
        pb = rig.pose.bones.get(bn)
        if not pb:
            continue
        if pb.rotation_mode == "QUATERNION":
            q = pb.rotation_quaternion
            ang = math.degrees(2 * math.acos(min(1.0, abs(q.w))))
            print(f"    {bn:10s} quat={tuple(round(v,4) for v in q)} angle={ang:.2f}deg "
                  f"loc={tuple(round(v,4) for v in pb.location)}")
        else:
            print(f"    {bn:10s} euler_deg={tuple(round(math.degrees(a),2) for a in pb.rotation_euler)} "
                  f"loc={tuple(round(v,4) for v in pb.location)} "
                  f"scale={tuple(round(v,4) for v in pb.scale)}")

    cz = (lo[2] + hi[2]) / 2
    if clip == "Happy":
        # arms: tight 3/4 front crop on the upper body
        aim((2.4, -6.0, cz + 0.15), (0, 0, cz + 0.05))
        cam.data.ortho_scale = 2.05
        shoot(OUT / "closeup-Happy-arms.png", (760, 760), 48)
        # feet: low angle looking slightly up at the underside
        aim((1.6, -5.2, lo[2] - 0.25), (0, 0, lo[2] + 0.18))
        cam.data.ortho_scale = 1.75
        shoot(OUT / "closeup-Happy-feet.png", (760, 760), 48)
    else:
        aim((2.2, -5.6, max(0.5, cz)), (0, 0, max(0.25, cz * 0.75)))
        cam.data.ortho_scale = 2.6
        shoot(OUT / "closeup-Sleep-contact.png", (860, 700), 48)

print("CLOSEUP_DONE")
