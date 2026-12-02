"""Collapse plush meshes to a single 'PlushUV' layer.

The tail already carried a 'UV贴图' layer, so the new PlushUV landed in slot 1
while the body's landed in slot 0. A glTF material can only point at one
texCoord index, so that mismatch would have made the tail sample the wrong UVs.
TailWhite has no texture of its own, so dropping the legacy layer is safe.
"""
import bpy
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-b3.blend"))

PLUSH = ["UsagiBody", "Ear_L", "Ear_R", "InnerEar_L", "InnerEar_R", "Tail"]
for name in PLUSH:
    obj = bpy.data.objects[name]
    m = obj.data
    keep = m.uv_layers.get("PlushUV")
    if keep is None:
        print(f"NO_PLUSHUV {name}")
        continue
    for layer in list(m.uv_layers):
        if layer != keep:
            m.uv_layers.remove(layer)
    m.uv_layers.active = keep
    print(f"FIXED {name}: layers={[l.name for l in m.uv_layers]}")

bpy.context.preferences.filepaths.save_version = 0
bpy.ops.wm.save_as_mainfile(filepath=str(ROOT / "usagi-v2-b3.blend"))
print("UV_FIX_DONE")
