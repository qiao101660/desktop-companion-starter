"""Export usagi-v2-final.glb with the same settings as the shipped asset."""
import bpy
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-final.blend"))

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

out = ROOT / "usagi-v2-final.glb"
bpy.ops.export_scene.gltf(filepath=str(out), **EXPORT)
print(f"FINAL_GLB_OK {out.stat().st_size} bytes")
