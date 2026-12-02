"""Write usagi-v2-A.blend / usagi-v2-B.blend with outline policy metadata."""
import bpy
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "source" / "usagi_rigged.blend"

for variant, policy, width in [
    ("A", "reduced-outline", 0.008),
    ("B", "no-outline", 0.0),
]:
    bpy.ops.wm.open_mainfile(filepath=str(SRC))
    rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
    rig["v2_variant"] = variant
    rig["outline_policy"] = policy
    rig["outline_width"] = width
    rig["asset_version"] = "2.0.0-candidate"
    rig["base_model"] = "assets/avatars/usagi/export/usagi.glb (unchanged)"
    out = ROOT / f"usagi-v2-{variant}.blend"
    bpy.ops.wm.save_as_mainfile(filepath=str(out))
    print(f"SAVED: {out.name}")
