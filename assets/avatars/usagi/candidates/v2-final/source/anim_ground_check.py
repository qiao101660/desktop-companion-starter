"""Per-clip grounding + symmetry sweep, driven from the NLA tracks.

Read-only: never saves the blend. Geometry is untouched this round - this only
measures whether the exported animation controllers keep the new arms and feet
grounded and symmetric.

Writes validation/acceptance/anim-ground.json and one extreme-pose proof shot
per clip (validation/acceptance/anim-<clip>.png).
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

# Neutral reference (no active action, only one NLA track soloed at a time).
if rig.animation_data:
    rig.animation_data.action = None

report = {}
REST_MIN_Z = -0.00175


def measure():
    """World-space min z and left/right foot width of the evaluated body mesh."""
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
    rw = float(right[:, 0].min()) if right.size else 0.0
    return minz, lw, rw


tracks = {t.name: t for t in rig.animation_data.nla_tracks}
for name, track in tracks.items():
    for other in rig.animation_data.nla_tracks:
        other.mute = (other is not track)
    strips = list(track.strips)
    f0 = int(min(s.frame_start for s in strips))
    f1 = int(max(s.frame_end for s in strips))

    rows = []
    for f in range(f0, f1 + 1):
        scene.frame_set(f)
        minz, lw, rw = measure()
        rows.append({"f": f, "minz": round(minz, 5),
                     "sym": round(abs(abs(lw) - abs(rw)), 6)})

    worst = min(rows, key=lambda r: r["minz"])
    report[name] = {
        "frame_range": [f0, f1],
        "min_z": worst["minz"],
        "min_z_frame": worst["f"],
        "min_z_vs_rest": round(worst["minz"] - REST_MIN_Z, 5),
        "max_min_z": max(r["minz"] for r in rows),
        "max_symmetry_error": max(r["sym"] for r in rows),
        "passes_ground": worst["minz"] > -0.02,
    }
    print(f"  {name}: frames {f0}-{f1} min_z={worst['minz']:.5f} @f{worst['f']} "
          f"sym_err={report[name]['max_symmetry_error']:.6f}")

    # Extreme-pose proof shot at the deepest contact frame.
    scene.frame_set(worst["f"])
    cam.location = (3.2, -7.4, 1.95)
    cam.rotation_euler = (Vector((0, 0, 1.45)) - cam.location).to_track_quat("-Z", "Y").to_euler()
    cam.data.ortho_scale = 3.55
    scene.render.resolution_x, scene.render.resolution_y = 520, 620
    scene.render.film_transparent = False
    scene.render.image_settings.file_format = "PNG"
    scene.cycles.samples = 24
    scene.render.filepath = str(OUT / f"anim-{name}.png")
    bpy.ops.render.render(write_still=True)
    print("SHOT", name, "frame", worst["f"])

# Blink drives eye shape keys only; the body mesh is untouched by it.
report["Blink"] = {"note": "shape-key only (no rig track); body geometry static",
                   "body_static": True, "passes_ground": True}

all_pass = all(v.get("passes_ground", True) for v in report.values())
report["_summary"] = {"all_clips_grounded": all_pass, "rest_min_z": REST_MIN_Z}

(OUT / "anim-ground.json").write_text(json.dumps(report, ensure_ascii=False, indent=2),
                                      encoding="utf-8")
print("ANIM_GROUND_JSON_WRITTEN")
print("ALL_CLIPS_GROUNDED:", all_pass)
