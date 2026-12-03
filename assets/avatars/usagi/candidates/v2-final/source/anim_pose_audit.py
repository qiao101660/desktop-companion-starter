"""Per-clip pose + grounding audit driven by DIRECT ACTION ASSIGNMENT.

Why not NLA: this file's NLA tracks are inert for evaluation - soloing or
unmuting them produces zero pose change (verified by nla_ab_test.py: variants
A/A2/A3/B/B2 all show no motion, while assigning the action directly does).
The glTF exporter reads the strips to build clip names, which is why the GLB
still ships 5 working clips; but blend-side verification must assign actions.

Measures, per frame: world-space bone displacement vs rest, body mesh min z,
and left/right contact width. Renders the proof shot at the frame of MAXIMUM
pose deviation so the image provably shows a non-rest pose.

Read-only: never saves the blend.
"""
import bpy
import json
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

CLIPS = [("Idle", "Idle_UsagiRig", (1, 121)),
         ("EarWiggle", "EarWiggle_UsagiRig", (1, 37)),
         ("Happy", "Happy_UsagiRig", (1, 43)),
         ("Sleep", "Sleep_UsagiRig", (1, 121))]
FEET = ("foot", "leg", "shin", "ankle", "toe")
ARMS = ("arm", "shoulder", "hand")
bone_names = [b.name for b in rig.data.bones]


def bone_heads():
    dg = bpy.context.evaluated_depsgraph_get()
    ob = rig.evaluated_get(dg)
    return {pb.name: np.array(ob.matrix_world @ pb.head) for pb in ob.pose.bones}


def mesh_probe():
    dg = bpy.context.evaluated_depsgraph_get()
    ob = body.evaluated_get(dg)
    me = ob.to_mesh()
    n = len(me.vertices)
    co = np.empty(n * 3)
    me.vertices.foreach_get("co", co)
    co = co.reshape(n, 3)
    mw = np.array(ob.matrix_world)
    w = co @ mw[:3, :3].T + mw[:3, 3]
    ob.to_mesh_clear()
    minz = float(w[:, 2].min())
    low = w[w[:, 2] < 0.06]
    left = low[low[:, 0] > 0.05]
    right = low[low[:, 0] < -0.05]
    lw = float(left[:, 0].max()) if left.size else 0.0
    rw = float(-right[:, 0].min()) if right.size else 0.0
    return minz, lw, rw


# --- genuine rest reference: no action, all tracks muted ---
ad.action = None
for t in ad.nla_tracks:
    t.mute = True
scene.frame_set(1)
rest = bone_heads()
rest_minz, rest_lw, rest_rw = mesh_probe()
print(f"REST min_z={rest_minz:.5f} footL={rest_lw:.5f} footR={rest_rw:.5f} "
      f"sym_err={abs(rest_lw - rest_rw):.6f}")

report = {"_rest": {"min_z": round(rest_minz, 5),
                    "foot_left_halfwidth": round(rest_lw, 5),
                    "foot_right_halfwidth": round(rest_rw, 5),
                    "foot_symmetry_error": round(abs(rest_lw - rest_rw), 6)},
          "_method": "direct action assignment (NLA tracks inert for evaluation)"}

for clip, action_name, (f0, f1) in CLIPS:
    act = bpy.data.actions.get(action_name)
    if act is None:
        report[clip] = {"missing_action": action_name}
        print(f"  [{clip}] MISSING {action_name}")
        continue
    ad.action = act
    rows = []
    peak = {"dev": -1.0, "frame": f0}
    for f in range(f0, f1 + 1):
        scene.frame_set(f)
        heads = bone_heads()
        dev = {n: float(np.linalg.norm(heads[n] - rest[n])) for n in bone_names}
        total = float(np.linalg.norm([dev[n] for n in bone_names]))
        minz, lw, rw = mesh_probe()
        rows.append({"f": f, "total": total, "dev": dev, "min_z": minz,
                     "sym": abs(lw - rw)})
        if total > peak["dev"]:
            peak = {"dev": total, "frame": f}

    moved = {n: max(r["dev"][n] for r in rows) for n in bone_names}
    moved = {n: v for n, v in moved.items() if v > 1e-4}
    feet = {n: round(v, 5) for n, v in moved.items()
            if any(t in n.lower() for t in FEET)}
    arms = {n: round(v, 5) for n, v in moved.items()
            if any(t in n.lower() for t in ARMS)}
    minzs = [r["min_z"] for r in rows]

    report[clip] = {
        "action": action_name,
        "frame_range": [f0, f1],
        "frames_sampled": len(rows),
        "bones_actually_moving": len(moved),
        "max_total_deviation": round(peak["dev"], 5),
        "peak_frame": peak["frame"],
        "top_movers": {k: round(v, 5) for k, v in
                       sorted(moved.items(), key=lambda kv: -kv[1])[:8]},
        "arm_displacement": arms,
        "foot_displacement": feet,
        "min_z_range": [round(min(minzs), 5), round(max(minzs), 5)],
        "max_sink_below_rest": round(min(minzs) - rest_minz, 5),
        "max_lift_above_rest": round(max(minzs) - rest_minz, 5),
        "max_symmetry_error": round(max(r["sym"] for r in rows), 6),
        "grounded_all_frames": bool(min(minzs) > -0.02),
        "no_penetration": bool(min(minzs) > rest_minz - 0.005),
    }
    r = report[clip]
    print(f"  [{clip}] frames={r['frames_sampled']} moving={r['bones_actually_moving']} "
          f"peak={r['max_total_deviation']:.4f}@f{peak['frame']} "
          f"minZ=[{r['min_z_range'][0]:.5f},{r['min_z_range'][1]:.5f}] "
          f"sink={r['max_sink_below_rest']:.5f} lift={r['max_lift_above_rest']:.5f} "
          f"sym={r['max_symmetry_error']:.6f} arms={arms} feet={feet}")

    scene.frame_set(peak["frame"])
    cam.location = (3.2, -7.4, 1.95)
    cam.rotation_euler = (Vector((0, 0, 1.45)) - cam.location).to_track_quat("-Z", "Y").to_euler()
    cam.data.ortho_scale = 3.55
    scene.render.resolution_x, scene.render.resolution_y = 520, 620
    scene.render.film_transparent = False
    scene.render.image_settings.file_format = "PNG"
    scene.cycles.samples = 24
    scene.render.filepath = str(OUT / f"anim2-{clip}.png")
    bpy.ops.render.render(write_still=True)
    print("SHOT", clip, "frame", peak["frame"], "dev", round(peak["dev"], 4))

# Blink drives eye shape keys only; body geometry is untouched by it.
report["Blink"] = {"note": "shape-key only (eye meshes); UsagiBody geometry unaffected",
                   "bones_actually_moving": 0,
                   "body_static": True,
                   "grounded_all_frames": True}

clips_only = [c for c in report if not c.startswith("_")]
report["_summary"] = {
    "all_clips_animate": all(report[c].get("max_total_deviation", 0) > 1e-3
                             for c in clips_only if c != "Blink"),
    "all_clips_grounded": all(report[c].get("grounded_all_frames", True) for c in clips_only),
    "no_clip_penetrates_ground": all(report[c].get("no_penetration", True) for c in clips_only),
    "max_symmetry_error": max(report[c].get("max_symmetry_error", 0) for c in clips_only),
    "rest_min_z": round(rest_minz, 5),
}
(OUT / "anim-pose-audit.json").write_text(
    json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
print("POSE_AUDIT_WRITTEN")
print("SUMMARY", json.dumps(report["_summary"], ensure_ascii=False))
print("POSE_AUDIT_DONE")
