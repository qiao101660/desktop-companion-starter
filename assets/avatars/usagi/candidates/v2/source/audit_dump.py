import bpy, json
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-A.blend"))
meshes = [o for o in bpy.data.objects if o.type == "MESH"]
rows = []
for o in sorted(meshes, key=lambda m: m.name):
    mats = [m.name for m in o.data.materials]
    rows.append({"name": o.name, "verts": len(o.data.vertices), "polys": len(o.data.polygons), "materials": mats, "groups": len(o.vertex_groups)})
print(json.dumps(rows, ensure_ascii=False, indent=1))
print("TOTAL_VERTS", sum(r["verts"] for r in rows))
print("MATERIALS", sorted({m for r in rows for m in r["materials"]}))
