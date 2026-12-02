"""Render clay and normal acceptance views with the same camera."""
import bpy
from pathlib import Path
from mathutils import Vector
ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-b2.blend"))
scene = bpy.context.scene
cam = bpy.data.objects["UsagiPreviewCamera"]
cam.location=(0,-8,1.60)
cam.rotation_euler=(Vector((0,0,1.6))-cam.location).to_track_quat("-Z","Y").to_euler()
cam.data.ortho_scale=3.75
scene.render.resolution_x, scene.render.resolution_y=720,900
scene.render.image_settings.file_format="PNG"
scene.render.film_transparent=True
scene.cycles.samples=40
BODYish={"UsagiBody","Ear_L","Ear_R","InnerEar_L","InnerEar_R","Arm_L","Arm_R","Leg_L","Leg_R","Foot_L","Foot_R","Tail"}
targets=[bpy.data.objects[n] for n in BODYish if n in bpy.data.objects]
orig={o.name:list(o.data.materials) for o in targets}

# clay: neutral unlit-ish PBR, keeps form readable
clay=bpy.data.materials.new("ClayMat"); clay.use_nodes=True
nt=clay.node_tree; nt.nodes.clear()
out=nt.nodes.new("ShaderNodeOutputMaterial")
bsdf=nt.nodes.new("ShaderNodeBsdfPrincipled")
bsdf.inputs["Base Color"].default_value=(0.72,0.68,0.60,1)
bsdf.inputs["Roughness"].default_value=0.85
nt.links.new(bsdf.outputs["BSDF"],out.inputs["Surface"])
for obj in targets:
    obj.data.materials.clear(); obj.data.materials.append(clay)
scene.render.filepath=str(ROOT/"preview-clay.png"); bpy.ops.render.render(write_still=True); print("SHOT clay")
for obj in targets:
    obj.data.materials.clear()
    for m in orig[obj.name]: obj.data.materials.append(m)

# normal RGB
nm=bpy.data.materials.new("NormalMat"); nm.use_nodes=True
nt=nm.node_tree; nt.nodes.clear()
out=nt.nodes.new("ShaderNodeOutputMaterial")
geom=nt.nodes.new("ShaderNodeNewGeometry")
add=nt.nodes.new("ShaderNodeVectorMath"); add.operation="ADD"; add.inputs[1].default_value=(1,1,1)
scl=nt.nodes.new("ShaderNodeVectorMath"); scl.operation="SCALE"; scl.inputs[3].default_value=0.5
em=nt.nodes.new("ShaderNodeEmission")
nt.links.new(geom.outputs["Normal"],add.inputs[0])
nt.links.new(add.outputs["Vector"],scl.inputs[0])
nt.links.new(scl.outputs["Vector"],em.inputs["Color"])
nt.links.new(em.outputs["Emission"],out.inputs["Surface"])
for obj in targets:
    obj.data.materials.clear(); obj.data.materials.append(nm)
scene.render.filepath=str(ROOT/"preview-normal.png"); bpy.ops.render.render(write_still=True); print("SHOT normal")
print("CLAY_NORMAL_DONE")
