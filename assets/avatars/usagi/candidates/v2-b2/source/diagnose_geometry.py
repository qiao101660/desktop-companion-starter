"""V2-b2 step 3: four-way belly geometry diagnosis. Same camera/model/bg."""
import bpy, math
from pathlib import Path
from mathutils import Vector
ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "validation" / "renders"
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-b2.blend"))
scene = bpy.context.scene
cam = bpy.data.objects["UsagiPreviewCamera"]
cam.location = (0, -8, 1.6)
cam.rotation_euler = (Vector((0,0,1.6))-cam.location).to_track_quat("-Z","Y").to_euler()
cam.data.ortho_scale = 3.75
scene.render.resolution_x, scene.render.resolution_y = 720, 900
scene.render.image_settings.file_format = "PNG"
scene.render.film_transparent = False
scene.cycles.samples = 24
bg = scene.world.node_tree.nodes.get("Background")
bg.inputs["Color"].default_value = (0.86, 0.86, 0.86, 1)

# strict neutral
rig = next(o for o in bpy.data.objects if o.type=="ARMATURE")
for bone in rig.pose.bones:
    bone.rotation_euler=(0,0,0); bone.location=(0,0,0); bone.scale=(1,1,1)
for o in bpy.data.objects:
    if o.type=="MESH" and o.data.shape_keys:
        for k in o.data.shape_keys.key_blocks: k.value=0

BODYish = {"UsagiBody","Ear_L","Ear_R","InnerEar_L","InnerEar_R","Arm_L","Arm_R","Leg_L","Leg_R","Foot_L","Foot_R","Tail"}
targets = [bpy.data.objects[n] for n in BODYish if n in bpy.data.objects]

# snapshot original materials
orig = {o.name: list(o.data.materials) for o in targets}

def shot(name):
    scene.render.filepath = str(OUT/f"{name}.png"); bpy.ops.render.render(write_still=True); print("SHOT",name)

# --- 1. original material + current lighting ---
shot("diag-1-original-material")

# --- 2. neutral grey + AO/indirect OFF ---
scene.cycles.max_bounces=0; scene.cycles.diffuse_bounces=0; scene.cycles.glossy_bounces=0
grey = bpy.data.materials.new("DiagGrey"); grey.use_nodes=True
nt=grey.node_tree; nt.nodes.clear()
o=nt.nodes.new("ShaderNodeOutputMaterial")
e=nt.nodes.new("ShaderNodeEmission"); e.inputs["Color"].default_value=(0.5,0.5,0.5,1)
nt.links.new(e.outputs["Emission"],o.inputs["Surface"])
for obj in targets:
    obj.data.materials.clear(); obj.data.materials.append(grey)
shot("diag-2-grey-no-ao")
for obj in targets:
    obj.data.materials.clear()
    for m in orig[obj.name]: obj.data.materials.append(m)
scene.cycles.max_bounces=12; scene.cycles.diffuse_bounces=4; scene.cycles.glossy_bounces=4

# --- 3. normal visualization (geometry normal -> RGB emission) ---
normmat = bpy.data.materials.new("DiagNormal"); normmat.use_nodes=True
nt=normmat.node_tree; nt.nodes.clear()
out=nt.nodes.new("ShaderNodeOutputMaterial")
geom=nt.nodes.new("ShaderNodeNewGeometry")
vecmath=nt.nodes.new("ShaderNodeVectorMath"); vecmath.operation="ADD"; vecmath.inputs[1].default_value=(1,1,1)
scale=nt.nodes.new("ShaderNodeVectorMath"); scale.operation="SCALE"; scale.inputs[3].default_value=0.5
emit=nt.nodes.new("ShaderNodeEmission")
nt.links.new(geom.outputs["Normal"],vecmath.inputs[0])
nt.links.new(vecmath.outputs["Vector"],scale.inputs[0])
nt.links.new(scale.outputs["Vector"],emit.inputs["Color"])
nt.links.new(emit.outputs["Emission"],out.inputs["Surface"])
for obj in targets:
    obj.data.materials.clear(); obj.data.materials.append(normmat)
shot("diag-3-normal-visualization")
for obj in targets:
    obj.data.materials.clear()
    for m in orig[obj.name]: obj.data.materials.append(m)

# --- 4. wireframe overlay on grey ---
for obj in targets:
    wire=obj.modifiers.new("DiagWire","WIREFRAME")
    wire.thickness=0.004
    wire.use_replace=True
    wire.material_offset=0
shot("diag-4-wireframe")
for obj in targets:
    for mod in list(obj.modifiers):
        if mod.name.startswith("DiagWire"): obj.modifiers.remove(mod)
print("DIAG_GEOMETRY_DONE")
