"""Render final acceptance views plus C / C-soft micro-fuzz closeups.

All shots share camera, model scale and lighting with the v2-b3 baseline so the
before/after comparison is fair.
"""
import bpy
import sys
from pathlib import Path
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import plush_materials_final as pm

bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-final.blend"))
pm.ensure_all()
scene = bpy.context.scene
cam = bpy.data.objects["UsagiPreviewCamera"]
scene.render.image_settings.file_format = "PNG"
scene.render.film_transparent = True
scene.cycles.samples = 48

OUT = ROOT / "validation" / "renders"
OUT.mkdir(parents=True, exist_ok=True)


def place(loc, target=(0, 0, 1.60), scale=3.75):
    cam.location = loc
    cam.rotation_euler = (Vector(target) - cam.location).to_track_quat("-Z", "Y").to_euler()
    cam.data.ortho_scale = scale


def shot(path, resolution=(720, 900)):
    scene.render.resolution_x, scene.render.resolution_y = resolution
    scene.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)
    print("SHOT", Path(path).name)


FRONT = (0, -8, 1.60)

# --- three-view of the final C-soft asset ------------------------------------
pm.assign("CSoft")
place(FRONT)
shot(OUT / "preview-front.png")
place((5.66, -5.66, 2.20))
shot(OUT / "preview-45deg.png")
place((8, -0.001, 1.60))
shot(OUT / "preview-side.png")

# --- micro-fuzz closeups: C vs C-soft, same crop and angle ------------------
# A shallow 3/4 angle makes the normal-map breakup readable.
closeup_loc = (2.6, -7.4, 1.25)
for variant, out_name in [("C", "fuzz-closeup-C.png"), ("CSoft", "fuzz-closeup-CSoft.png")]:
    pm.assign(variant)
    place(closeup_loc, target=(0, 0, 1.05), scale=1.35)
    shot(OUT / out_name, resolution=(900, 900))

# --- limb detail (the actual change in this round) --------------------------
pm.assign("CSoft")
place((0, -8, 0.74), target=(0, 0, 0.74), scale=1.10)
shot(OUT / "detail-arms.png", resolution=(700, 700))
place((5.66, -5.66, 0.30), target=(0, 0, 0.18), scale=1.30)
shot(OUT / "detail-feet.png", resolution=(700, 700))

pm.assign("CSoft")
print("RENDER_FINAL_DONE")
