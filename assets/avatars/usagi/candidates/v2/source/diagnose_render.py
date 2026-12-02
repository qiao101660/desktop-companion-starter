"""Render isolation tests: AO off, contact shadows off, neutral material, bind pose."""
import bpy, math
from pathlib import Path
from mathutils import Vector
ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "validation" / "diagnostics"
OUT.mkdir(parents=True, exist_ok=True)
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-B.blend"))
scene = bpy.context.scene
rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")

# strict neutral
for bone in rig.pose.bones:
    bone.rotation_euler = (0,0,0); bone.location = (0,0,0); bone.scale = (1,1,1)
for o in bpy.data.objects:
    if o.type == "MESH" and o.data.shape_keys:
        for k in o.data.shape_keys.key_blocks: k.value = 0

cam = bpy.data.objects["UsagiPreviewCamera"]
cam.location = (0,-8,1.6)
cam.rotation_euler = (Vector((0,0,1.6))-cam.location).to_track_quat("-Z","Y").to_euler()
cam.data.ortho_scale = 3.75
scene.render.resolution_x, scene.render.resolution_y = 720, 900
scene.render.image_settings.file_format = "PNG"
scene.render.film_transparent = False

def shot(name):
    scene.render.filepath = str(OUT / f"{name}.png")
    bpy.ops.render.render(write_still=True)
    print("SHOT", name)

# 1. Baseline PBR
scene.render.engine = "CYCLES"
scene.cycles.samples = 24
scene.cycles.max_bounces = 12
scene.render.film_transparent = True
shot("01-baseline-pbr")

# 2. AO off: disable indirect/diffuse bounces (Cycles has no AO toggle)
scene.cycles.max_bounces = 0
scene.cycles.diffuse_bounces = 0
scene.cycles.glossy_bounces = 0
shot("02-no-indirect-no-ao")

# 3. Contact shadows off: disable all light shadows
scene.cycles.max_bounces = 12
scene.cycles.diffuse_bounces = 4
scene.cycles.glossy_bounces = 4
for light in [o for o in bpy.data.objects if o.type == "LIGHT"]:
    light.data.use_shadow = False
shot("03-no-contact-shadows")

# restore shadows
for light in [o for o in bpy.data.objects if o.type == "LIGHT"]:
    light.data.use_shadow = True

# 4. Neutral flat material (emission, ignores lights entirely)
flat = bpy.data.materials.new("FlatNeutral")
flat.use_nodes = True
nt = flat.node_tree; nt.nodes.clear()
o = nt.nodes.new("ShaderNodeOutputMaterial")
e = nt.nodes.new("ShaderNodeEmission"); e.inputs["Color"].default_value=(0.85,0.80,0.68,1)
nt.links.new(e.outputs["Emission"], o.inputs["Surface"])
saved = {}
for obj in bpy.data.objects:
    if obj.type=="MESH" and obj.name not in {"Eye_L","Eye_R","Mouth","Brow_L","Brow_R"}:
        saved[obj.name] = list(obj.data.materials)
        obj.data.materials.clear(); obj.data.materials.append(flat)
scene.render.film_transparent = False
shot("04-neutral-material")
for n,m in saved.items():
    obj = bpy.data.objects[n]; obj.data.materials.clear()
    for mat in m: obj.data.materials.append(mat)

# 5. Bind pose raw mesh (armature modifier disabled, rest shape)
scene.render.film_transparent = True
for obj in bpy.data.objects:
    if obj.type == "MESH":
        for mod in obj.modifiers:
            if mod.type == "ARMATURE": mod.show_viewport = False
shot("05-bind-pose-raw")
for obj in bpy.data.objects:
    if obj.type == "MESH":
        for mod in obj.modifiers:
            if mod.type == "ARMATURE": mod.show_viewport = True
print("DIAGNOSE_RENDER_DONE")
