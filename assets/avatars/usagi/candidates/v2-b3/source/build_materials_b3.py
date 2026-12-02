"""V2-b3 step 3: build A/B/C plush material candidates + box-projected UVs.

A = current original material (control)
B = cream high-roughness matte soft-vinyl
C = B + low-strength micro-fuzz normal + roughness map

Geometry is untouched: only a UV layer is added (needed for the tiling detail
map). No remesh, no smooth, no cross-section rebuild.
"""
import bpy
import numpy as np
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TEX = ROOT / "textures"

bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-b3.blend"))

PLUSH_YELLOW = ["UsagiBody", "Ear_L", "Ear_R"]
PLUSH_PINK = ["InnerEar_L", "InnerEar_R"]
PLUSH_WHITE = ["Tail"]
ALL_PLUSH = PLUSH_YELLOW + PLUSH_PINK + PLUSH_WHITE

CUBE_SIZE = 0.8  # ~4 texture tiles across the character height (3.2 BU)


def box_project_uv(obj, layer_name="PlushUV", cube=CUBE_SIZE):
    """Per-face box projection, numpy-vectorised and headless-safe.

    Equivalent to Blender's cube_project but avoids the operator's context
    requirements in background mode. Uniform texel density everywhere, which is
    what makes a tiling micro-fuzz map read evenly across the whole body.
    """
    m = obj.data
    nl, nv, npoly = len(m.loops), len(m.vertices), len(m.polygons)

    verts = np.empty(nv * 3, dtype=np.float64)
    m.vertices.foreach_get("co", verts)
    verts = verts.reshape(nv, 3)

    loop_vidx = np.empty(nl, dtype=np.int32)
    m.loops.foreach_get("vertex_index", loop_vidx)

    loop_total = np.empty(npoly, dtype=np.int32)
    m.polygons.foreach_get("loop_total", loop_total)
    poly_normals = np.empty(npoly * 3, dtype=np.float64)
    m.polygons.foreach_get("normal", poly_normals)
    poly_normals = poly_normals.reshape(npoly, 3)

    poly_of_loop = np.repeat(np.arange(npoly), loop_total)
    co = verts[loop_vidx]
    n = poly_normals[poly_of_loop]

    axis = np.argmax(np.abs(n), axis=1)
    u = np.where(axis == 0, co[:, 1], np.where(axis == 1, co[:, 0], co[:, 0]))
    v = np.where(axis == 0, co[:, 2], np.where(axis == 1, co[:, 2], co[:, 1]))
    uv = np.stack([u, v], axis=1) / cube

    layer = m.uv_layers.get(layer_name) or m.uv_layers.new(name=layer_name)
    layer.data.foreach_set("uv", uv.ravel())
    m.update()
    return layer.name


for name in ALL_PLUSH:
    obj = bpy.data.objects[name]
    layer = box_project_uv(obj)
    print(f"UV {name}: layer={layer} loops={len(obj.data.loops)}")


def clear_nodes(mat):
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return nt, bsdf, out


def plush_material(name, base_color, roughness, fuzz=False, specular=0.22):
    mat = bpy.data.materials.get(name) or bpy.data.materials.new(name)
    nt, bsdf, out = clear_nodes(mat)
    bsdf.inputs["Base Color"].default_value = base_color
    bsdf.inputs["Roughness"].default_value = roughness
    bsdf.inputs["Metallic"].default_value = 0.0
    if "Specular IOR Level" in bsdf.inputs:
        bsdf.inputs["Specular IOR Level"].default_value = specular
    if "Sheen Weight" in bsdf.inputs:
        bsdf.inputs["Sheen Weight"].default_value = 0.0  # stay pure standard PBR

    if fuzz:
        # micro-fuzz normal: low strength so it never reads as bumpy plastic
        tex_n = nt.nodes.new("ShaderNodeTexImage")
        tex_n.image = bpy.data.images.load(str(TEX / "fuzz-normal.png"), check_existing=True)
        tex_n.image.colorspace_settings.name = "Non-Color"
        tex_n.interpolation = "Linear"
        tex_n.extension = "REPEAT"
        tex_n.label = "Fuzz Normal (tiling)"
        nrm = nt.nodes.new("ShaderNodeNormalMap")
        nrm.inputs["Strength"].default_value = 0.35
        nrm.space = "TANGENT"
        nt.links.new(tex_n.outputs["Color"], nrm.inputs["Color"])
        nt.links.new(nrm.outputs["Normal"], bsdf.inputs["Normal"])

        # roughness variation: subtle fibre scatter, not dirt
        tex_r = nt.nodes.new("ShaderNodeTexImage")
        tex_r.image = bpy.data.images.load(str(TEX / "fuzz-roughness.png"), check_existing=True)
        tex_r.image.colorspace_settings.name = "Non-Color"
        tex_r.interpolation = "Linear"
        tex_r.extension = "REPEAT"
        tex_r.label = "Fuzz Roughness (tiling)"
        nt.links.new(tex_r.outputs["Color"], bsdf.inputs["Roughness"])
    return mat


# --- B: cream matte soft vinyl -------------------------------------------------
B_YELLOW = plush_material("Plush_B_MatteVinyl", (0.985, 0.880, 0.640, 1.0), 0.93)
B_PINK = plush_material("Plush_B_Pink", (0.913, 0.474, 0.571, 1.0), 0.90)
B_WHITE = plush_material("Plush_B_White", (1.0, 1.0, 1.0, 1.0), 0.95)

# --- C: B + micro-fuzz --------------------------------------------------------
C_YELLOW = plush_material("Plush_C_MicroFuzz", (0.985, 0.880, 0.640, 1.0), 0.93, fuzz=True)
C_PINK = plush_material("Plush_C_Pink", (0.913, 0.474, 0.571, 1.0), 0.90, fuzz=True)
C_WHITE = plush_material("Plush_C_White", (1.0, 1.0, 1.0, 1.0), 0.95, fuzz=True)

VARIANTS = {
    "A": {"UsagiBody": "UsagiYellow", "Ear_L": "UsagiYellow", "Ear_R": "UsagiYellow",
          "InnerEar_L": "InnerEarPink", "InnerEar_R": "InnerEarPink", "Tail": "TailWhite"},
    "B": {"UsagiBody": "Plush_B_MatteVinyl", "Ear_L": "Plush_B_MatteVinyl",
          "Ear_R": "Plush_B_MatteVinyl", "InnerEar_L": "Plush_B_Pink",
          "InnerEar_R": "Plush_B_Pink", "Tail": "Plush_B_White"},
    "C": {"UsagiBody": "Plush_C_MicroFuzz", "Ear_L": "Plush_C_MicroFuzz",
          "Ear_R": "Plush_C_MicroFuzz", "InnerEar_L": "Plush_C_Pink",
          "InnerEar_R": "Plush_C_Pink", "Tail": "Plush_C_White"},
}


def assign(variant):
    for obj_name, mat_name in VARIANTS[variant].items():
        obj = bpy.data.objects[obj_name]
        mat = bpy.data.materials[mat_name]
        obj.data.materials.clear()
        obj.data.materials.append(mat)


# Leave the file on C (recommended candidate) and keep A/B materials available.
assign("C")
rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
rig["asset_version"] = "2.3.0-b3-candidate"
rig["outline_policy"] = "no-outline"
rig["plush_material_active"] = "C"
rig["plush_uv_cube_size"] = CUBE_SIZE

bpy.context.preferences.filepaths.save_version = 0
bpy.ops.wm.save_as_mainfile(filepath=str(ROOT / "usagi-v2-b3.blend"))
print("B3_MATERIALS_SAVED")

# --- export one GLB per variant ----------------------------------------------
EXPORT = dict(export_format="GLB", use_selection=True, export_animations=True,
              export_animation_mode="ACTIONS", export_skins=True, export_morph=True,
              export_morph_normal=False, export_morph_tangent=False,
              export_cameras=False, export_lights=False, export_yup=True,
              export_extras=True, export_def_bones=True, export_apply=False,
              export_frame_range=False, export_force_sampling=True,
              export_merge_animation="NLA_TRACK", export_anim_slide_to_zero=True,
              export_image_format="PNG")

meshes = [o for o in bpy.data.objects if o.type == "MESH"]
bpy.ops.object.select_all(action="DESELECT")
for o in meshes:
    o.select_set(True)
rig.select_set(True)
bpy.context.view_layer.objects.active = rig

for variant in ["A", "B", "C"]:
    assign(variant)
    out = ROOT / "export" / f"usagi-v2-b3-{variant}.glb"
    bpy.ops.export_scene.gltf(filepath=str(out), **EXPORT)
    print(f"EXPORTED {variant}: {out.name} {out.stat().st_size} bytes")

assign("C")
bpy.ops.wm.save_as_mainfile(filepath=str(ROOT / "usagi-v2-b3.blend"))
print("B3_BUILD_DONE")
