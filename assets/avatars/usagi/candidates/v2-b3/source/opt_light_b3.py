"""V2-b3 step 2: converge lighting between b1 (too flat) and b2 (too contrasty).

Root cause of the grey-yellow belly shadow: b2's world colour was a cool
blue-grey (0.62, 0.66, 0.74). Ambient fill tinting a cream-yellow body with a
cool hue desaturates it into grey-yellow. Fix = warm the ambient and raise its
strength, not raise exposure.
"""
import bpy
from pathlib import Path
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-b3.blend"))
scene = bpy.context.scene


def area(name, loc, energy, size, color=(1, 1, 1), target=(0, 0, 1.5)):
    obj = bpy.data.objects.get(name)
    data = obj.data if obj else bpy.data.lights.new(name, "AREA")
    if not obj:
        obj = bpy.data.objects.new(name, data)
        scene.collection.objects.link(obj)
    data.energy = energy
    data.shape = "DISK"
    data.size = size
    data.color = color
    obj.location = loc
    obj.rotation_euler = (Vector(target) - obj.location).to_track_quat("-Z", "Y").to_euler()
    return obj


# --- ambient: warm neutral instead of cool blue-grey, strength between b1/b2 ---
bg = scene.world.node_tree.nodes.get("Background")
bg.inputs["Color"].default_value = (0.74, 0.71, 0.65, 1)   # warm, keeps cream yellow
bg.inputs["Strength"].default_value = 0.50                  # b1=0.60, b2=0.38 -> 0.50

# --- key: slightly softer than b2, still directional enough to keep form ---
area("KeySoftbox", (-3.5, -4.5, 6), 380, 5.2, target=(0, 0, 1.5))         # b2=420/4.5
area("FillSoftbox", (4.0, -2.5, 3.5), 300, 4.2, color=(1.0, 0.97, 0.93),
     target=(0, 0, 1.2))                                                   # b2=220
area("SideKicker", (5.0, -1.2, 2.2), 150, 3.2, color=(1.0, 0.94, 0.86),
     target=(0, 0, 1.1))                                                   # b2=130
area("EarRim", (0.5, 3.0, 5.0), 320, 3.2, target=(0, 0, 1.8))

# --- gentle warm bounce that lifts the belly shadow without flattening form ---
bounce = area("BellyBounce", (0.0, -3.0, 0.15), 70, 3.0, color=(1.0, 0.95, 0.88),
              target=(0, 0, 1.0))
bounce.data.use_shadow = False

# --- contact shadow: key keeps casting, small-ish source for grounding ---
key = bpy.data.objects["KeySoftbox"]
key.data.use_shadow = True

# Keep exposure untouched (spec: don't hide local problems behind exposure).
scene.view_settings.view_transform = "Standard"
scene.view_settings.look = "None"
scene.view_settings.exposure = -1.0

bpy.context.preferences.filepaths.save_version = 0
bpy.ops.wm.save_as_mainfile(filepath=str(ROOT / "usagi-v2-b3.blend"))
print("B3_LIGHT_OK")
