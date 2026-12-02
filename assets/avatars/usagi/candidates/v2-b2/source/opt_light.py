"""V2-b2 step 2: restore curved-surface shading while keeping AO silhouette."""
import bpy
from pathlib import Path
from mathutils import Vector
ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-b2.blend"))
scene = bpy.context.scene

def find_light(name):
    return bpy.data.objects.get(name)

# Remove the b1 over-flat belly fill; replace with a gentle side kicker.
old = find_light("BellyFill")
if old:
    bpy.data.objects.remove(old, do_unlink=True)

def area(name, loc, energy, size, color=(1,1,1), target=(0,0,1.5)):
    obj = find_light(name)
    data = obj.data if obj else bpy.data.lights.new(name, "AREA")
    if not obj:
        obj = bpy.data.objects.new(name, data); scene.collection.objects.link(obj)
    data.energy = energy; data.shape="DISK"; data.size=size; data.color=color
    obj.location = loc
    obj.rotation_euler = (Vector(target)-obj.location).to_track_quat("-Z","Y").to_euler()
    return obj

# b2 light rig: lower ambient, more directional key, gentle side bounce.
bg = scene.world.node_tree.nodes.get("Background")
bg.inputs["Color"].default_value = (0.62, 0.66, 0.74, 1)
bg.inputs["Strength"].default_value = 0.38
area("KeySoftbox", (-3.5, -4.5, 6), 420, 4.5, target=(0,0,1.5))
area("FillSoftbox", (4.0, -2.5, 3.5), 220, 4.0, target=(0,0,1.2))
area("SideKicker", (5.0, -1.0, 2.2), 130, 3.0, color=(1.0,0.94,0.86), target=(0,0,1.1))
area("EarRim", (0.5, 3.0, 5.0), 340, 3.2, target=(0,0,1.8))

# Keep contact shadow: ensure key casts shadow, small enough for grounding.
find_light("KeySoftbox").data.use_shadow = True
scene.view_settings.view_transform="Standard"
scene.view_settings.look="None"
scene.view_settings.exposure=-1.0

bpy.context.preferences.filepaths.save_version = 0
bpy.ops.wm.save_as_mainfile(filepath=str(ROOT / "usagi-v2-b2.blend"))
print("LIGHT_OPTIMIZED")
