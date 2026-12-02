import bpy
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "source" / "usagi_rigged.blend"))
rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
rig["asset_version"] = "2.1.0-b1-candidate"
rig["outline_policy"] = "no-outline"
rig["base_model"] = "assets/avatars/usagi/export/usagi.glb (unchanged)"
bpy.context.preferences.filepaths.save_version = 0
bpy.ops.wm.save_as_mainfile(filepath=str(ROOT / "usagi-v2-b1.blend"))
print("SAVED usagi-v2-b1.blend")
