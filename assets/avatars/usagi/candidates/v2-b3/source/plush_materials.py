"""Single source of truth for the A/B/C plush material sets (idempotent)."""
import bpy
from pathlib import Path

TEX = Path(__file__).resolve().parents[1] / "textures"

# Exact original values, restored from the v2-b2 material audit.
SPEC = {
    # name:                (base_rgba,                    roughness, spec_level, fuzz)
    "UsagiYellow":         ((1.000, 0.871, 0.546, 1.0), 0.78, 0.28, False),
    "InnerEarPink":        ((0.913, 0.474, 0.571, 1.0), 0.90, 0.28, False),
    "TailWhite":           ((1.000, 1.000, 1.000, 1.0), 0.95, 0.28, False),
    "Plush_B_MatteVinyl":  ((0.985, 0.868, 0.545, 1.0), 0.93, 0.22, False),
    "Plush_B_Pink":        ((0.913, 0.474, 0.571, 1.0), 0.90, 0.22, False),
    "Plush_B_White":       ((1.000, 1.000, 1.000, 1.0), 0.95, 0.22, False),
    "Plush_C_MicroFuzz":   ((0.985, 0.868, 0.545, 1.0), 0.93, 0.22, True),
    "Plush_C_Pink":        ((0.913, 0.474, 0.571, 1.0), 0.90, 0.22, True),
    "Plush_C_White":       ((1.000, 1.000, 1.000, 1.0), 0.95, 0.22, True),
}


def build(name, color, roughness, spec, fuzz):
    """(Re)build a plush material from its spec. Returns True if created."""
    mat = bpy.data.materials.get(name)
    created = mat is None
    if created:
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
        # stay on plain standard PBR: no sheen extension, no hair systems
        bsdf.inputs["Sheen Weight"].default_value = 0.0

    if fuzz:
        tex_n = nt.nodes.new("ShaderNodeTexImage")
        tex_n.image = bpy.data.images.load(str(TEX / "fuzz-normal.png"), check_existing=True)
        tex_n.image.reload()
        tex_n.image.colorspace_settings.name = "Non-Color"
        tex_n.interpolation = "Linear"
        tex_n.extension = "REPEAT"
        tex_n.label = "Fuzz Normal (tiling)"
        nrm = nt.nodes.new("ShaderNodeNormalMap")
        nrm.space = "TANGENT"
        nrm.inputs["Strength"].default_value = 0.60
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
    return created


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
        obj.data.materials.clear()
        obj.data.materials.append(bpy.data.materials[mat_name])


def ensure_all():
    for name, (color, rough, spec, fuzz) in SPEC.items():
        if build(name, color, rough, spec, fuzz):
            print(f"CREATED {name}")
