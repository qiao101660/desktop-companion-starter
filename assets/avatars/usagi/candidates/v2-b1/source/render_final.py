import bpy
from pathlib import Path
from mathutils import Vector
ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-b1.blend"))
scene = bpy.context.scene
cam = bpy.data.objects["UsagiPreviewCamera"]
cam.location = (3.4, -7.2, 2.1)
cam.rotation_euler = (Vector((0,0,1.5))-cam.location).to_track_quat("-Z","Y").to_euler()
cam.data.ortho_scale = 3.6
scene.render.resolution_x, scene.render.resolution_y = 720, 900
scene.render.image_settings.file_format = "PNG"
scene.render.film_transparent = True
scene.cycles.samples = 40
scene.render.filepath = str(ROOT / "preview-final-lighting.png")
bpy.ops.render.render(write_still=True)
print("FINAL_LIGHTING_OK")
