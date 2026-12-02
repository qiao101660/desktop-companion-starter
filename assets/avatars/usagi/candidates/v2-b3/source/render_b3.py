"""Render b3 acceptance views: A/B/C material comparison + C three-view.

Identical camera, model size and lighting across every shot.
"""
import bpy
import sys
from pathlib import Path
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import plush_materials as pm

bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-b3.blend"))
pm.ensure_all()
scene = bpy.context.scene
cam = bpy.data.objects["UsagiPreviewCamera"]
scene.render.resolution_x, scene.render.resolution_y = 720, 900
scene.render.image_settings.file_format = "PNG"
scene.render.film_transparent = True
scene.cycles.samples = 40

OUT = ROOT / "validation" / "renders"
OUT.mkdir(parents=True, exist_ok=True)


def place(loc, target=(0, 0, 1.60), scale=3.75):
    cam.location = loc
    cam.rotation_euler = (Vector(target) - cam.location).to_track_quat("-Z", "Y").to_euler()
    cam.data.ortho_scale = scale


def shot(path):
    scene.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)
    print("SHOT", Path(path).name)


FRONT = (0, -8, 1.60)

# --- A/B/C at the same camera and lighting -----------------------------------
place(FRONT)
for variant in ["A", "B", "C"]:
    pm.assign(variant)
    shot(OUT / f"mat-{variant}-front.png")

# --- final candidate C: three-view ------------------------------------------
pm.assign("C")
place(FRONT)
shot(OUT / "preview-front.png")
place((5.66, -5.66, 2.20))
shot(OUT / "preview-45deg.png")
place((8, -0.001, 1.60))
shot(OUT / "preview-side.png")

print("RENDER_B3_DONE")
