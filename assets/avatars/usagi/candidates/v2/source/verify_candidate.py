import bpy, json
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
report = {}
for variant in ["A", "B"]:
    bpy.ops.wm.open_mainfile(filepath=str(ROOT / f"usagi-v2-{variant}.blend"))
    rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
    meshes = [o for o in bpy.data.objects if o.type == "MESH"]
    eyes = bpy.data.objects.get("Eye_L")
    mouth = bpy.data.objects.get("Mouth")
    # weight sanity: every deform mesh vertex must have >=1 group with weight>0
    bad = 0
    for o in meshes:
        if not o.vertex_groups:
            continue
        for v in o.data.vertices:
            total = sum(g.weight for g in v.groups)
            if total < 0.5:
                bad += 1
    report[variant] = {
        "bones": len(rig.data.bones),
        "meshes": len(meshes),
        "actions": len(bpy.data.actions),
        "action_names": [a.name for a in bpy.data.actions],
        "morph_Eye_L": len(eyes.data.shape_keys.key_blocks) - 1 if eyes and eyes.data.shape_keys else 0,
        "morph_Mouth": len(mouth.data.shape_keys.key_blocks) - 1 if mouth and mouth.data.shape_keys else 0,
        "bad_weight_vertices": bad,
        "outline_policy": rig.get("outline_policy"),
        "blend_texts": [t.name for t in bpy.data.texts],
    }
print(json.dumps(report, ensure_ascii=False, indent=2))
(ROOT / "validation" / "candidate-verification.json").write_text(
    json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
