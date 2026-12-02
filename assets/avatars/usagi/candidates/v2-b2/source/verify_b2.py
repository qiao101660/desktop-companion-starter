import bpy, json
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT/"usagi-v2-b2.blend"))
rig=next(o for o in bpy.data.objects if o.type=="ARMATURE")
meshes=[o for o in bpy.data.objects if o.type=="MESH"]
eye=bpy.data.objects["Eye_L"]; mouth=bpy.data.objects["Mouth"]
bad=sum(1 for o in meshes for v in o.data.vertices if sum(g.weight for g in v.groups)<0.5)
report={"bones":len(rig.data.bones),"meshes":len(meshes),"actions":len(bpy.data.actions),
 "action_names":sorted(a.name for a in bpy.data.actions),
 "morph_Eye_L":len(eye.data.shape_keys.key_blocks)-1,"morph_Mouth":len(mouth.data.shape_keys.key_blocks)-1,
 "bad_weight_vertices":bad,"outline_policy":rig.get("outline_policy"),
 "lights":sorted(o.name for o in bpy.data.objects if o.type=="LIGHT")}
print(json.dumps(report,ensure_ascii=False,indent=2))
(ROOT/"validation"/"b2-verification.json").write_text(json.dumps(report,ensure_ascii=False,indent=2),encoding="utf-8")
