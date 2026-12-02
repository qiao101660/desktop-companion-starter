"""Full regression for the final asset: bones, weights, morphs, animations, symmetry, grounding."""
import bpy
import json
import numpy as np
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-final.blend"))

rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
meshes = [o for o in bpy.data.objects if o.type == "MESH"]
eye = bpy.data.objects["Eye_L"]
mouth = bpy.data.objects["Mouth"]
body = bpy.data.objects["UsagiBody"]

# -- weights: every vertex must be fully bound --
bad = 0
loose = []
for o in meshes:
    for v in o.data.vertices:
        total = sum(g.weight for g in v.groups)
        if total < 0.5:
            bad += 1
            if len(loose) < 5:
                loose.append((o.name, v.index, round(total, 4)))

# -- bounds / grounding / height --
allz = [(o.matrix_world @ v.co).z for o in meshes for v in o.data.vertices]
minz, maxz = min(allz), max(allz)

# -- ground contact: lowest points must be near z=0 --
world = np.array([(o.matrix_world @ v.co)[:] for o in meshes for v in o.data.vertices])
ground = world[world[:, 2] < 0.02]

# -- left/right symmetry of the whole silhouette --
# Mirror every vertex about x=0 and compare against the nearest real vertex.
# A symmetric model yields a very small mean nearest-neighbour distance.
from mathutils import kdtree
kd = kdtree.KDTree(len(world))
for i, p in enumerate(world):
    kd.insert((p[0], p[1], p[2]), i)
kd.balance()
mirror_err = []
step = max(1, len(world) // 4000)
for p in world[::step]:
    co, idx, dist = kd.find((-p[0], p[1], p[2]))
    mirror_err.append(dist)
sym_mean = float(np.mean(mirror_err))
sym_max = float(np.max(mirror_err))

# -- foot width from ground-level vertices --
footband = world[(world[:, 2] < 0.15) & (np.abs(world[:, 0]) > 0.10)]
foot_x_max = float(np.abs(footband[:, 0]).max()) if len(footband) else 0.0
left = footband[footband[:, 0] > 0]
right = footband[footband[:, 0] < 0]
foot_width_L = float(left[:, 0].max() - left[:, 0].min()) if len(left) else 0.0
foot_width_R = float(right[:, 0].max() - right[:, 0].min()) if len(right) else 0.0

report = {
    "bones": len(rig.data.bones),
    "bone_names": sorted(b.name for b in rig.data.bones),
    "meshes": len(meshes),
    "actions": len(bpy.data.actions),
    "action_names": sorted(a.name for a in bpy.data.actions),
    "morph_Eye_L": len(eye.data.shape_keys.key_blocks) - 1,
    "morph_Mouth": len(mouth.data.shape_keys.key_blocks) - 1,
    "bad_weight_vertices": bad,
    "loose_samples": loose,
    "min_z_world": round(minz, 4),
    "total_height": round(maxz - minz, 4),
    "ground_contact_vertices": int(len(ground)),
    "mirror_mean_error": round(sym_mean, 6),
    "mirror_max_error": round(sym_max, 6),
    "foot_outer_x": round(foot_x_max, 4),
    "foot_width_L": round(foot_width_L, 4),
    "foot_width_R": round(foot_width_R, 4),
    "foot_symmetry_delta": round(abs(foot_width_L - foot_width_R), 6),
    "outline_policy": rig.get("outline_policy"),
    "plush_material_active": rig.get("plush_material_active"),
    "plush_normal_strength": rig.get("plush_normal_strength"),
    "lighting_baseline": rig.get("lighting_baseline"),
    "materials": sorted(m.name for m in bpy.data.materials),
    "uv_layers_plush": {n: [l.name for l in bpy.data.objects[n].data.uv_layers]
                        for n in ["UsagiBody", "Ear_L", "Ear_R", "InnerEar_L", "InnerEar_R", "Tail"]},
    "blend_texts": [t.name for t in bpy.data.texts],
    "lights": sorted(o.name for o in bpy.data.objects if o.type == "LIGHT"),
}
print(json.dumps(report, ensure_ascii=False, indent=2))
(ROOT / "validation" / "final-verification.json").write_text(
    json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
