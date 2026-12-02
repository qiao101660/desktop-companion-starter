"""Final plush material sets: A / B / C / C-soft (single source of truth).

C-soft = C with the normal-map strength reduced by exactly 15%:
0.60 -> 0.51. Everything else (base colour, roughness map, UVs, lights) is
identical, so the only difference between C and C-soft is fuzz amplitude.
"""
import bpy
from pathlib import Path

TEX = Path(__file__).resolve().parents[1] / "textures"

C_NORMAL_STRENGTH = 0.60
CSOFT_NORMAL_STRENGTH = 0.51  # 0.60 * 0.85 = -15%

# name:              (base_rgba,                     roughness, spec, normal_strength)
SPEC = {
    # A: shipped original (control)
    "UsagiYellow":          ((1.000, 0.871, 0.546, 1.0), 0.78, 0.28, 0),
    "InnerEarPink":         ((0.913, 0.474, 0.571, 1.0), 0.90, 0.28, 0),
    "TailWhite":            ((1.000, 1.000, 1.000, 1.0), 0.95, 0.28, 0),
    # B: cream matte soft vinyl, no maps
    "Plush_B_MatteVinyl":   ((0.985, 0.868, 0.545, 1.0), 0.93, 0.22, 0),
    "Plush_B_Pink":         ((0.913, 0.474, 0.571, 1.0), 0.90, 0.22, 0),
    "Plush_B_White":        ((1.000, 1.000, 1.000, 1.0), 0.95, 0.22, 0),
    # C: B + micro-fuzz at original strength
    "Plush_C_MicroFuzz":    ((0.985, 0.868, 0.545, 1.0), 0.93, 0.22, C_NORMAL_STRENGTH),
    "Plush_C_Pink":         ((0.913, 0.474, 0.571, 1.0), 0.90, 0.22, C_NORMAL_STRENGTH),
    "Plush_C_White":        ((1.000, 1.000, 1.000, 1.0), 0.95, 0.22, C_NORMAL_STRENGTH),
    # C-soft: B + micro-fuzz, 15% gentler normal
    "Plush_CSoft_MicroFuzz": ((0.985, 0.868, 0.545, 1.0), 0.93, 0.22, CSOFT_NORMAL_STRENGTH),
    "Plush_CSoft_Pink":      ((0.913, 0.474, 0.571, 1.0), 0.90, 0.22, CSOFT_NORMAL_STRENGTH),
    "Plush_CSoft_White":     ((1.000, 1.000, 1.000, 1.0), 0.95, 0.22, CSOFT_NORMAL_STRENGTH),
}

PLUSH_YELLOW = ["UsagiBody", "Ear_L", "Ear_R"]
PLUSH_PINK = ["InnerEar_L", "InnerEar_R"]
PLUSH_WHITE = ["Tail"]
ALL_PLUSH = PLUSH_YELLOW + PLUSH_PINK + PLUSH_WHITE


def build(name, color, roughness, spec, normal_strength):
    mat = bpy.data.materials.get(name)
    if mat is None:
        mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    bsdf.inputs["Base Color"].default_value = color
    bsdf.inputs["Roughness"].default_value = roughness
    bsdf.inputs["Metallic"].default_value = 0.0
    if "Specular IOR Level" in bsdf.inputs:
        bsdf.inputs["Specular IOR Level"].default_value = spec
    if "Sheen Weight" in bsdf.inputs:
        bsdf.inputs["Sheen Weight"].default_value = 0.0  # plain standard PBR only

    if normal_strength > 0:
        tex_n = nt.nodes.new("ShaderNodeTexImage")
        tex_n.image = bpy.data.images.load(str(TEX / "fuzz-normal.png"), check_existing=True)
        tex_n.image.reload()
        tex_n.image.colorspace_settings.name = "Non-Color"
        tex_n.interpolation = "Linear"
        tex_n.extension = "REPEAT"
        tex_n.label = "Fuzz Normal (tiling)"
        nrm = nt.nodes.new("ShaderNodeNormalMap")
        nrm.space = "TANGENT"
        nrm.inputs["Strength"].default_value = normal_strength
        nt.links.new(tex_n.outputs["Color"], nrm.inputs["Color"])
        nt.links.new(nrm.outputs["Normal"], bsdf.inputs["Normal"])

        tex_r = nt.nodes.new("ShaderNodeTexImage")
        tex_r.image = bpy.data.images.load(str(TEX / "fuzz-roughness.png"), check_existing=True)
        tex_r.image.reload()
        tex_r.image.colorspace_settings.name = "Non-Color"
        tex_r.interpolation = "Linear"
        tex_r.extension = "REPEAT"
        tex_r.label = "Fuzz Roughness (tiling)"
        nt.links.new(tex_r.outputs["Color"], bsdf.inputs["Roughness"])

    mat.use_fake_user = True
    return mat


def ensure_all():
    for name, (color, rough, spec, nrm) in SPEC.items():
        build(name, color, rough, spec, nrm)


def _variant(stem):
    return {
        **{n: f"Plush_{stem}_MicroFuzz" if stem in ("C", "CSoft") else "Plush_B_MatteVinyl"
           for n in PLUSH_YELLOW},
        **{n: f"Plush_{stem}_Pink" for n in PLUSH_PINK},
        **{n: f"Plush_{stem}_White" for n in PLUSH_WHITE},
    }


VARIANTS = {
    "A": {"UsagiBody": "UsagiYellow", "Ear_L": "UsagiYellow", "Ear_R": "UsagiYellow",
          "InnerEar_L": "InnerEarPink", "InnerEar_R": "InnerEarPink", "Tail": "TailWhite"},
    "B": {**{n: "Plush_B_MatteVinyl" for n in PLUSH_YELLOW},
          **{n: "Plush_B_Pink" for n in PLUSH_PINK},
          **{n: "Plush_B_White" for n in PLUSH_WHITE}},
    "C": {**{n: "Plush_C_MicroFuzz" for n in PLUSH_YELLOW},
          **{n: "Plush_C_Pink" for n in PLUSH_PINK},
          **{n: "Plush_C_White" for n in PLUSH_WHITE}},
    "CSoft": {**{n: "Plush_CSoft_MicroFuzz" for n in PLUSH_YELLOW},
              **{n: "Plush_CSoft_Pink" for n in PLUSH_PINK},
              **{n: "Plush_CSoft_White" for n in PLUSH_WHITE}},
}


def assign(variant):
    for obj_name, mat_name in VARIANTS[variant].items():
        obj = bpy.data.objects[obj_name]
        obj.data.materials.clear()
        obj.data.materials.append(bpy.data.materials[mat_name])
