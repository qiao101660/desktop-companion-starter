import bpy, json
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-b1.blend"))
rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
meshes = [o for o in bpy.data.objects if o.type == "MESH"]
eye = bpy.data.objects["Eye_L"]; mouth = bpy.data.objects["Mouth"]
bad = 0
for o in meshes:
    for v in o.data.vertices:
        if sum(g.weight for g in v.groups) < 0.5: bad += 1
# foot ground check: min z of body+feet in world (rest pose)
body = bpy.data.objects["UsagiBody"]
minz = min((body.matrix_world @ v.co).z for v in body.data.vertices)
report = {
  "bones": len(rig.data.bones),
  "meshes": len(meshes),
  "actions": len(bpy.data.actions),
  "action_names": sorted(a.name for a in bpy.data.actions),
  "morph_Eye_L": len(eye.data.shape_keys.key_blocks)-1,
  "morph_Mouth": len(mouth.data.shape_keys.key_blocks)-1,
  "bad_weight_vertices": bad,
  "body_min_z_world": round(minz,4),
  "outline_policy": rig.get("outline_policy"),
  "blend_texts": [t.name for t in bpy.data.texts],
}
print(json.dumps(report, ensure_ascii=False, indent=2))
(ROOT/"validation"/"b1-verification.json").write_text(json.dumps(report,ensure_ascii=False,indent=2),encoding="utf-8")
