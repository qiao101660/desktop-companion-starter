"""Make all A/B/C plush materials persist across save/reload."""
import bpy
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-b3.blend"))

# Exact original values, restored from the v2-b2 material audit.
ORIGINALS = {
    "UsagiYellow":    ((1.000, 0.871, 0.546, 1.0), 0.78, 0.28),
    "InnerEarPink":   ((0.913, 0.474, 0.571, 1.0), 0.90, 0.28),
    "TailWhite":      ((1.000, 1.000, 1.000, 1.0), 0.95, 0.28),
}

for name, (color, rough, spec) in ORIGINALS.items():
    mat = bpy.data.materials.get(name)
    if mat is None:
        mat = bpy.data.materials.new(name)
        mat.use_nodes = True
        nt = mat.node_tree
        nt.nodes.clear()
        out = nt.nodes.new("ShaderNodeOutputMaterial")
        bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
        nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
        bsdf.inputs["Base Color"].default_value = color
        bsdf.inputs["Roughness"].default_value = rough
        bsdf.inputs["Metallic"].default_value = 0.0
        if "Specular IOR Level" in bsdf.inputs:
            bsdf.inputs["Specular IOR Level"].default_value = spec
        print(f"RESTORED {name}")
    mat.use_fake_user = True

for name in ["Plush_B_MatteVinyl", "Plush_B_Pink", "Plush_B_White",
             "Plush_C_MicroFuzz", "Plush_C_Pink", "Plush_C_White"]:
    mat = bpy.data.materials.get(name)
    if mat:
        mat.use_fake_user = True
    else:
        print(f"MISSING {name}")

bpy.context.preferences.filepaths.save_version = 0
bpy.ops.wm.save_as_mainfile(filepath=str(ROOT / "usagi-v2-b3.blend"))
print("MATERIALS_PERSISTED:", sorted(m.name for m in bpy.data.materials))
