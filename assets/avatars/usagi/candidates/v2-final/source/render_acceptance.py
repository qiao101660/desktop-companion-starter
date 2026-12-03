"""V2-final acceptance renders: front / 45deg / side / back.

Unified camera (ortho 3.75) and the frozen b3 lighting stored in the blend.
Read-only: resets pose/morphs in memory only, NEVER saves the file.
Outputs validation/acceptance/acc-{view}.png with true alpha for white/dark
background composition.
"""
import bpy
from pathlib import Path
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "validation" / "acceptance"
OUT.mkdir(parents=True, exist_ok=True)

bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-final.blend"))
scene = bpy.context.scene
cam = bpy.data.objects["UsagiPreviewCamera"]
scene.render.resolution_x, scene.render.resolution_y = 720, 900
scene.render.image_settings.file_format = "PNG"
scene.render.film_transparent = True
scene.cycles.samples = 40

# --- force the neutral basis: bones zeroed, morphs cleared, NLA muted ---------
rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
for bone in rig.pose.bones:
    bone.rotation_euler = (0, 0, 0)
    bone.location = (0, 0, 0)
    bone.scale = (1, 1, 1)
for o in bpy.data.objects:
    if o.type == "MESH" and o.data.shape_keys:
        for k in o.data.shape_keys.key_blocks:
            k.value = 0
if rig.animation_data and rig.animation_data.nla_tracks:
    for t in rig.animation_data.nla_tracks:
        t.mute = True
if rig.animation_data:
    rig.animation_data.action = None
for o in bpy.data.objects:
    if o.type == "MESH" and o.animation_data:
        o.animation_data.action = None
        if o.animation_data.nla_tracks:
            for t in o.animation_data.nla_tracks:
                t.mute = True


def shot(name, loc, target=(0, 0, 1.60), scale=3.75):
    cam.location = loc
    cam.rotation_euler = (Vector(target) - cam.location).to_track_quat("-Z", "Y").to_euler()
    cam.data.ortho_scale = scale
    scene.render.filepath = str(OUT / f"acc-{name}.png")
    bpy.ops.render.render(write_still=True)
    print("SHOT", name)


shot("front", (0, -8, 1.60))
shot("45deg", (5.66, -5.66, 2.20))
shot("side", (8, -0.001, 1.60))
shot("back", (0, 8, 1.60), (0, 0, 1.60))

print("ACCEPTANCE_RENDERS_DONE")
