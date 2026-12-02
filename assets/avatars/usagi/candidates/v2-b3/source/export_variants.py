"""Export one GLB per material variant from the saved b3 blend."""
import bpy
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-b3.blend"))
import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
import plush_materials as pm
pm.ensure_all()

VARIANTS = {
    "A": {"UsagiBody": "UsagiYellow", "Ear_L": "UsagiYellow", "Ear_R": "UsagiYellow",
          "InnerEar_L": "InnerEarPink", "InnerEar_R": "InnerEarPink", "Tail": "TailWhite"},
    "B": {"UsagiBody": "Plush_B_MatteVinyl", "Ear_L": "Plush_B_MatteVinyl",
          "Ear_R": "Plush_B_MatteVinyl", "InnerEar_L": "Plush_B_Pink",
          "InnerEar_R": "Plush_B_Pink", "Tail": "Plush_B_White"},
    "C": {"UsagiBody": "Plush_C_MicroFuzz", "Ear_L": "Plush_C_MicroFuzz",
          "Ear_R": "Plush_C_MicroFuzz", "InnerEar_L": "Plush_C_Pink",
          "InnerEar_R": "Plush_C_Pink", "Tail": "Plush_C_White"},
}

EXPORT = dict(export_format="GLB", use_selection=True, export_animations=True,
              export_animation_mode="ACTIONS", export_skins=True, export_morph=True,
              export_morph_normal=False, export_morph_tangent=False,
              export_cameras=False, export_lights=False, export_yup=True,
              export_extras=True, export_def_bones=True, export_apply=False,
              export_frame_range=False, export_force_sampling=True,
              export_merge_animation="NLA_TRACK", export_anim_slide_to_zero=True,
              export_image_format="AUTO")

rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
meshes = [o for o in bpy.data.objects if o.type == "MESH"]
bpy.ops.object.select_all(action="DESELECT")
for o in meshes:
    o.select_set(True)
rig.select_set(True)
bpy.context.view_layer.objects.active = rig

(ROOT / "export").mkdir(parents=True, exist_ok=True)
for variant in ["A", "B", "C"]:
    for obj_name, mat_name in VARIANTS[variant].items():
        obj = bpy.data.objects[obj_name]
        obj.data.materials.clear()
        obj.data.materials.append(bpy.data.materials[mat_name])
    out = ROOT / "export" / f"usagi-v2-b3-{variant}.glb"
    bpy.ops.export_scene.gltf(filepath=str(out), **EXPORT)
    print(f"EXPORTED {variant}: {out.stat().st_size} bytes")
print("EXPORT_DONE")
