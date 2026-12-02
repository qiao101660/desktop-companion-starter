"""Assemble usagi-v2-final.blend from the rebuilt rig.

Pipeline: rebuilt geometry (build_final.py) -> Day 1-3 animations
(build_final_animations.py) -> this script, which:
  1. replaces the inherited b1 light rig with the exact b3 light rig
     (spec: overall brightness must NOT change),
  2. adds a single uniform box-projected UV layer to the plush shells,
  3. installs A/B/C/C-soft materials and activates C-soft,
  4. writes asset metadata and saves the deliverable blend.
"""
import bpy
import sys
import numpy as np
from pathlib import Path
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import plush_materials_final as pm

bpy.ops.wm.open_mainfile(filepath=str(ROOT / "source" / "usagi_rigged.blend"))
scene = bpy.context.scene

# ---------------------------------------------------------------- 1. lighting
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


# b1 left a "BellyFill" behind; b3 removed it. Delete it so no stray fill
# brightens the belly and changes the converged exposure.
old = bpy.data.objects.get("BellyFill")
if old:
    bpy.data.objects.remove(old, do_unlink=True)

bg = scene.world.node_tree.nodes.get("Background")
bg.inputs["Color"].default_value = (0.74, 0.71, 0.65, 1)
bg.inputs["Strength"].default_value = 0.50
area("KeySoftbox", (-3.5, -4.5, 6), 380, 5.2, target=(0, 0, 1.5))
area("FillSoftbox", (4.0, -2.5, 3.5), 300, 4.2, color=(1.0, 0.97, 0.93), target=(0, 0, 1.2))
area("SideKicker", (5.0, -1.2, 2.2), 150, 3.2, color=(1.0, 0.94, 0.86), target=(0, 0, 1.1))
area("EarRim", (0.5, 3.0, 5.0), 320, 3.2, target=(0, 0, 1.8))
bounce = area("BellyBounce", (0.0, -3.0, 0.15), 70, 3.0,
              color=(1.0, 0.95, 0.88), target=(0, 0, 1.0))
bounce.data.use_shadow = False
bpy.data.objects["KeySoftbox"].data.use_shadow = True

scene.view_settings.view_transform = "Standard"
scene.view_settings.look = "None"
scene.view_settings.exposure = -1.0
scene.view_settings.gamma = 1

# ---------------------------------------------------------------------- 2. UV
CUBE_SIZE = 0.8


def box_project_uv(obj, layer_name="PlushUV", cube=CUBE_SIZE):
    m = obj.data
    nl, nv, npoly = len(m.loops), len(m.vertices), len(m.polygons)
    verts = np.empty(nv * 3, dtype=np.float64)
    m.vertices.foreach_get("co", verts)
    verts = verts.reshape(nv, 3)
    loop_vidx = np.empty(nl, dtype=np.int32)
    m.loops.foreach_get("vertex_index", loop_vidx)
    loop_total = np.empty(npoly, dtype=np.int32)
    m.polygons.foreach_get("loop_total", loop_total)
    pn = np.empty(npoly * 3, dtype=np.float64)
    m.polygons.foreach_get("normal", pn)
    pn = pn.reshape(npoly, 3)
    poly_of_loop = np.repeat(np.arange(npoly), loop_total)
    co = verts[loop_vidx]
    axis = np.argmax(np.abs(pn[poly_of_loop]), axis=1)
    u = np.where(axis == 0, co[:, 1], np.where(axis == 1, co[:, 0], co[:, 0]))
    v = np.where(axis == 0, co[:, 2], np.where(axis == 1, co[:, 2], co[:, 1]))
    uv = np.stack([u, v], axis=1) / cube
    layer = m.uv_layers.get(layer_name) or m.uv_layers.new(name=layer_name)
    layer.data.foreach_set("uv", uv.ravel())
    m.update()
    return layer


for name in pm.ALL_PLUSH:
    obj = bpy.data.objects[name]
    keep = box_project_uv(obj)
    obj.data.uv_layers.active = keep
    for layer in list(obj.data.uv_layers):
        if layer != keep:
            obj.data.uv_layers.remove(layer)
    print(f"UV {name}: {[l.name for l in obj.data.uv_layers]}")

# ----------------------------------------------------------------- 3. material
pm.ensure_all()
pm.assign("CSoft")

rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
rig["asset_version"] = "2.4.0-final"
rig["outline_policy"] = "no-outline"
rig["plush_material_active"] = "C-soft"
rig["plush_normal_strength"] = pm.CSOFT_NORMAL_STRENGTH
rig["plush_normal_strength_reference_C"] = pm.C_NORMAL_STRENGTH
rig["plush_uv_cube_size"] = CUBE_SIZE
rig["lighting_baseline"] = "v2-b3 (unchanged: warm ambient 0.50, exposure -1.0)"
rig["limb_refinement"] = "v2-final: thicker rounded arms, wider symmetric feet, shoulder/ankle fillets"

bpy.context.preferences.filepaths.save_version = 0
bpy.ops.wm.save_as_mainfile(filepath=str(ROOT / "usagi-v2-final.blend"))
print("FINALIZE_OK")
