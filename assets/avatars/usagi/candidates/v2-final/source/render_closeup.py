"""Fast limb closeups for geometry iteration."""
import bpy, sys
from pathlib import Path
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
TAG = sys.argv[-1] if "--tag" in sys.argv else "iter"
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "source" / "usagi_rigged.blend"))
scene = bpy.context.scene
cam = bpy.data.objects["UsagiPreviewCamera"]
scene.render.resolution_x, scene.render.resolution_y = 700, 700
scene.render.image_settings.file_format = "PNG"
scene.render.film_transparent = True
scene.cycles.samples = 32

OUT = ROOT / "validation" / "renders"
OUT.mkdir(parents=True, exist_ok=True)


def shot(name, loc, target, scale):
    cam.location = loc
    cam.rotation_euler = (Vector(target) - cam.location).to_track_quat("-Z", "Y").to_euler()
    cam.data.ortho_scale = scale
    scene.render.filepath = str(OUT / f"{name}.png")
    bpy.ops.render.render(write_still=True)
    print("SHOT", name)


shot(f"limb-{TAG}-arm-front", (0, -8, 0.74), (0, 0, 0.74), 1.10)
shot(f"limb-{TAG}-feet-front", (0, -8, 0.12), (0, 0, 0.12), 1.10)
shot(f"limb-{TAG}-arm-side", (8, -0.001, 0.74), (0, 0, 0.74), 1.10)
shot(f"limb-{TAG}-feet-45", (5.66, -5.66, 0.30), (0, 0, 0.18), 1.30)
print("CLOSEUP_DONE")
