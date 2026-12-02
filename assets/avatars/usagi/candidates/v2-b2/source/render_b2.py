"""Render b2 acceptance views. Identical camera/size/background to b1."""
import bpy
from pathlib import Path
from mathutils import Vector
ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-b2.blend"))
scene = bpy.context.scene
cam = bpy.data.objects["UsagiPreviewCamera"]
scene.render.resolution_x, scene.render.resolution_y = 720, 900
scene.render.image_settings.file_format = "PNG"
scene.render.film_transparent = True
scene.cycles.samples = 40

def shot(name, loc, target=(0,0,1.60), scale=3.75):
    cam.location=loc
    cam.rotation_euler=(Vector(target)-cam.location).to_track_quat("-Z","Y").to_euler()
    cam.data.ortho_scale=scale
    scene.render.filepath=str(ROOT/f"{name}.png")
    bpy.ops.render.render(write_still=True); print("SHOT",name)

shot("preview-front",(0,-8,1.60))
shot("preview-45deg",(5.66,-5.66,2.20))
shot("preview-side",(8,-0.001,1.60))
print("RENDER_B2_DONE")
