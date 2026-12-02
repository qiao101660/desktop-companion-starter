import bpy, sys
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import plush_materials as pm

bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-b3.blend"))
pm.ensure_all()
pm.assign("C")
print("MATERIALS:", sorted(m.name for m in bpy.data.materials))
bpy.context.preferences.filepaths.save_version = 0
bpy.ops.wm.save_as_mainfile(filepath=str(ROOT / "usagi-v2-b3.blend"))
print("APPLY_DONE")
