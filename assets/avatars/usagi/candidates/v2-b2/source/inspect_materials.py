import bpy, json
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-b2.blend"))

print("=== MATERIALS ===")
for m in bpy.data.materials:
    nodes = []
    if m.use_nodes:
        for n in m.node_tree.nodes:
            info = {"type": n.type, "name": n.name}
            if n.type == "BSDF_PRINCIPLED":
                for key in ["Base Color", "Roughness", "Metallic", "Subsurface Weight", "Sheen Weight", "Specular IOR Level", "IOR"]:
                    if key in n.inputs:
                        v = n.inputs[key].default_value
                        if hasattr(v, "__len__"):
                            v = [round(x, 3) for x in v]
                        else:
                            v = round(v, 4)
                        info[key] = v
            nodes.append(info)
    print(json.dumps({"material": m.name, "nodes": nodes}, ensure_ascii=False))

print("=== UV MAPS ===")
for o in bpy.data.objects:
    if o.type == "MESH":
        uvs = [uv.name for uv in o.data.uv_layers]
        print(f"{o.name}: uv={uvs} verts={len(o.data.vertices)} mats={[m.name for m in o.data.materials]}")
