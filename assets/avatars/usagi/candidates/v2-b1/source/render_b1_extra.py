"""Render b1 no-AO diagnostic and confirm final lighting."""
import bpy
from pathlib import Path
from mathutils import Vector
ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "source" / "usagi_rigged.blend"))
scene = bpy.context.scene
cam = bpy.data.objects["UsagiPreviewCamera"]
cam.location = (0,-8,1.6)
cam.rotation_euler = (Vector((0,0,1.6))-cam.location).to_track_quat("-Z","Y").to_euler()
cam.data.ortho_scale = 3.75
scene.render.resolution_x, scene.render.resolution_y = 720, 900
scene.render.image_settings.file_format = "PNG"
scene.render.film_transparent = True
scene.cycles.samples = 24

# no-AO / no-indirect
scene.cycles.max_bounces = 0
scene.cycles.diffuse_bounces = 0
scene.cycles.glossy_bounces = 0
scene.render.filepath = str(ROOT / "validation" / "renders" / "preview-no-ao.png")
bpy.ops.render.render(write_still=True)
print("NO_AO_RENDER_OK")
