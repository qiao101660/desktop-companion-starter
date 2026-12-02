"""Build an editable, rigged Usagi fan-art model and export a GLB.

Usage:
  blender --background --python source/create_usagi.py
  blender --background --python source/create_usagi.py -- --skip-renders

Blender 5.x. No third-party add-ons or external textures are required.
All mesh coordinates are in Blender design units, Z-up, front=-Y.
"""
from pathlib import Path
import bpy
import math
import json
import sys
from mathutils import Vector, Matrix

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "source"
EXPORT = ROOT / "export"
VALIDATION = ROOT / "validation"
RENDERS = VALIDATION / "renders"
EXPRESSIONS = VALIDATION / "expressions"
for directory in [SOURCE, EXPORT, VALIDATION, RENDERS, EXPRESSIONS, ROOT / "textures", ROOT / "animations"]:
    directory.mkdir(parents=True, exist_ok=True)

SKIP_RENDERS = "--skip-renders" in sys.argv
bpy.context.preferences.filepaths.save_version = 0
bpy.ops.object.select_all(action="SELECT")
bpy.ops.object.delete(use_global=False)
for block in list(bpy.data.materials):
    bpy.data.materials.remove(block)

scene = bpy.context.scene
scene.unit_settings.system = "METRIC"
scene.unit_settings.scale_length = 0.1
scene.render.engine = "CYCLES"
scene.cycles.samples = 32
scene.cycles.use_denoising = True
scene.render.resolution_x = 720
scene.render.resolution_y = 900
scene.render.resolution_percentage = 100
scene.render.image_settings.file_format = "PNG"
scene.render.image_settings.color_mode = "RGBA"
scene.render.film_transparent = True
scene.world.use_nodes = True
scene.world.node_tree.nodes.get("Background").inputs["Color"].default_value = (1, 1, 1, 1)
scene.world.node_tree.nodes.get("Background").inputs["Strength"].default_value = 0.45
# Standard preserves the reference's pale yellow instead of AgX's grey cast.
scene.view_settings.view_transform = "Standard"
scene.view_settings.look = "None"
scene.view_settings.exposure = -1.0
scene.view_settings.gamma = 1


def linear_channel(value):
    return value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4


def material(name, hex_color, roughness=0.78):
    rgb = [int(hex_color[i:i + 2], 16) / 255.0 for i in (1, 3, 5)]
    mat = bpy.data.materials.new(name)
    mat.diffuse_color = (*[linear_channel(v) for v in rgb], 1)
    mat.use_nodes = True
    # Blender 5.x localizes node names ("原理化 BSDF" under zh-CN), so look up
    # by node type and socket identifier instead of display name.
    principled = next((n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None)
    if principled is None:
        principled = mat.node_tree.nodes.new("ShaderNodeBsdfPrincipled")
    base = principled.inputs.get("Base Color") or next(
        (s for s in principled.inputs if s.identifier == "Base Color"), None
    )
    base.default_value = mat.diffuse_color
    rough = next((s for s in principled.inputs if s.identifier == "Roughness"), None)
    if rough:
        rough.default_value = roughness
    spec = next((s for s in principled.inputs if s.identifier == "Specular IOR Level"), None)
    if spec:
        spec.default_value = 0.28
    return mat


# v2: sampled visually from the user-supplied illustration, not official colors.
YELLOW = material("UsagiYellow", "#FFF0C3")
PINK = material("InnerEarPink", "#F5B7C7", 0.9)
INK = material("FaceInk", "#191713", 0.9)
WHITE = material("EyeHighlight", "#FFFFFF", 0.9)
# v3: fluffy white tail, distinct from the cream body (three-view reference).
TAIL_WHITE = material("TailWhite", "#FFFFFF", 0.95)
created = []


def register(obj, name, mat):
    obj.name = name
    if hasattr(obj.data, "materials"):
        obj.data.materials.clear()
        obj.data.materials.append(mat)
    if obj.type == "MESH":
        for polygon in obj.data.polygons:
            polygon.use_smooth = True
    created.append(obj)
    return obj


def uv_sphere(name, location, scale, mat, segments=32, rings=24, rotation=(0, 0, 0)):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=segments, ring_count=rings, radius=1.0, location=location, rotation=rotation)
    obj = bpy.context.object
    obj.scale = scale
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    return register(obj, name, mat)


def select_only(objects):
    bpy.ops.object.select_all(action="DESELECT")
    for obj in objects:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = objects[0]


def clamp(value):
    return max(0.0, min(1.0, value))


def smoothstep(value):
    value = clamp(value)
    return value * value * (3.0 - 2.0 * value)


# A single continuous pear-shaped surface: no separate bobble-head/neck.
# (z, half-width, half-depth), traced from the user's front silhouette.
PROFILE = [
    (0.16, 0.03, 0.03), (0.20, 0.39, 0.23), (0.28, 0.55, 0.31),
    # v2-b1: monotone-decreasing flare slope from the belly up to the head.
    # Old v2 knots gave dx/dz = 0.455, 0.476, 0.667, 0.312, 0.575 — a spike
    # at 0.86->1.04, a collapse, then a rebound at 1.28->1.50 that produced
    # the "waist then bulge" and amplified AO into a dark horizontal band.
    # New widths are solved so segment slopes decrease monotonically
    # (0.636, 0.533, 0.467, 0.233, 0.127) while the head half-width at z=1.50
    # remains exactly 1.10 and total height 3.20 is unchanged.
    (0.43, 0.68, 0.37), (0.65, 0.82, 0.42),
    (0.86, 0.932, 0.445), (1.04, 1.016, 0.47),
    (1.28, 1.072, 0.49), (1.50, 1.10, 0.50),
    (1.74, 1.045, 0.48), (1.94, 0.93, 0.43), (2.12, 0.75, 0.35),
    (2.26, 0.48, 0.24), (2.32, 0.22, 0.13), (2.34, 0.003, 0.003),
]


def profile_at(z):
    for index, ((za, xa, ya), (zb, xb, yb)) in enumerate(zip(PROFILE, PROFILE[1:])):
        if za <= z <= zb:
            t = (z - za) / (zb - za)
            before = PROFILE[max(0, index - 1)]
            after = PROFILE[min(len(PROFILE) - 1, index + 2)]
            # Nonuniform cubic Hermite: smooth cheek silhouette, no straight
            # segments at profile knots. Used by both body and face attachments.
            values = []
            for axis in (1, 2):
                a, b = PROFILE[index][axis], PROFILE[index + 1][axis]
                ma = (b - before[axis]) / (zb - before[0])
                mb = (after[axis] - a) / (after[0] - za)
                value = ((2*t**3 - 3*t**2 + 1)*a + (t**3 - 2*t**2 + t)*(zb-za)*ma
                         + (-2*t**3 + 3*t**2)*b + (t**3 - t**2)*(zb-za)*mb)
                values.append(max(0.003, value))
            return tuple(values)
    return PROFILE[0][1:] if z < PROFILE[0][0] else PROFILE[-1][1:]


def build_body():
    vertices, faces = [], []
    rows, cols = 112, 64
    for row in range(rows + 1):
        z = 0.16 + (2.34 - 0.16) * row / rows
        rx, ry = profile_at(z)
        for col in range(cols):
            angle = math.tau * col / cols
            vertices.append((rx * math.cos(angle), ry * math.sin(angle), z))
    for row in range(rows):
        for col in range(cols):
            a, b = row * cols + col, row * cols + (col + 1) % cols
            faces.append((a, b, b + cols, a + cols))
    faces.extend([tuple(reversed(range(cols))), tuple(rows * cols + col for col in range(cols))])
    mesh = bpy.data.meshes.new("ContinuousSilhouette")
    mesh.from_pydata(vertices, [], faces)
    mesh.update()
    obj = bpy.data.objects.new("Body", mesh)
    scene.collection.objects.link(obj)
    return register(obj, "Body", YELLOW)


body_parts = [build_body()]
for side, suffix in [(1, "L"), (-1, "R")]:
    # v2-final limbs. Two fixes over v2:
    #  1) The arm's widest section used to sit exactly on the body surface
    #     (centre x=0.83 vs body half-width 0.82), so it erupted at full width
    #     and read as a hard step. Pulling the centre inside lets the taper
    #     emerge gradually.
    #  2) The feet only touched the body underside (foot top z=0.179 vs body
    #     underside z=0.189 at that x), leaving a sharp concave notch. They are
    #     now seated deeper and bridged by an ankle fillet.
    body_parts.append(uv_sphere(f"Arm_{suffix}", (side * 0.815, -0.012, 0.735), (0.150, 0.180, 0.215), YELLOW, 32, 24, (0, side * -0.62, 0)))
    body_parts.append(uv_sphere(f"Shoulder_{suffix}", (side * 0.775, -0.012, 0.735), (0.095, 0.190, 0.235), YELLOW, 32, 24, (0, side * -0.62, 0)))
    body_parts.append(uv_sphere(f"Leg_{suffix}", (side * 0.28, 0, 0.18), (0.095, 0.15, 0.18), YELLOW, 28, 20))
    body_parts.append(uv_sphere(f"Foot_{suffix}", (side * 0.285, -0.028, 0.0936), (0.118, 0.178, 0.098), YELLOW, 28, 20))
    body_parts.append(uv_sphere(f"Ankle_{suffix}", (side * 0.283, -0.024, 0.1476), (0.132, 0.166, 0.098), YELLOW, 28, 20))


def ear_ring(t):
    # v2: front-to-back thickness (ry) increased ~35% for a plushier ear;
    # the tip now rounds off gradually instead of collapsing to a point.
    samples = [
        (0.00, 0.105, 0.098),
        (0.12, 0.118, 0.110),
        (0.35, 0.126, 0.114),
        (0.62, 0.121, 0.110),
        (0.85, 0.112, 0.100),
        (0.94, 0.095, 0.085),
        (0.985, 0.060, 0.055),
        (1.00, 0.018, 0.018),
    ]
    for (ta, xa, ya), (tb, xb, yb) in zip(samples, samples[1:]):
        if ta <= t <= tb:
            blend = (t - ta) / (tb - ta)
            return xa + (xb - xa) * blend, ya + (yb - ya) * blend
    return samples[-1][1:]


def ear_weights(t):
    segment = clamp(t) * 2.0
    if segment <= 1.0:
        return (("Base", 1.0 - segment), ("Mid", segment))
    return (("Mid", 2.0 - segment), ("Tip", segment - 1.0))


def build_outer_ear(side, suffix):
    vertices, faces = [], []
    ring_values = [i / 32 for i in range(33)]
    around = 24
    for t in ring_values:
        rx, ry = ear_ring(t)
        for j in range(around):
            angle = math.tau * j / around
            vertices.append((side * (0.120 + 0.015 * t) + rx * math.cos(angle), ry * math.sin(angle), 2.24 + 0.96 * t))
    for row in range(len(ring_values) - 1):
        for col in range(around):
            a = row * around + col
            b = row * around + (col + 1) % around
            faces.append((a, b, b + around, a + around))
    faces.append(tuple(reversed(tuple(range(around)))))
    faces.append(tuple((len(ring_values) - 1) * around + j for j in range(around)))
    mesh = bpy.data.meshes.new(f"Ear_{suffix}_Mesh")
    mesh.from_pydata(vertices, [], faces)
    mesh.update()
    obj = bpy.data.objects.new(f"Ear_{suffix}", mesh)
    scene.collection.objects.link(obj)
    register(obj, f"Ear_{suffix}", YELLOW)
    obj["ear_weights"] = True
    return obj


def build_inner_ear(side, suffix):
    rows, cols = 22, 12
    vertices, faces = [], []
    for row in range(rows + 1):
        u = row / rows
        t = 0.05 + 0.91 * u
        rx, ry = ear_ring(t)
        patch_width = 0.76 * max(0.015, math.sin(math.pi * u)) ** 0.20
        for col in range(cols + 1):
            lateral = patch_width * (-1.0 + 2.0 * col / cols)
            x = rx * lateral
            # v2: protrusion scaled with the thicker ear so the pink patch
            # stays flush against the front surface without sinking in.
            y = -ry * math.sqrt(max(0, 1.0 - lateral * lateral)) - 0.006
            vertices.append((side * (0.120 + 0.015 * t) + x, y, 2.24 + 0.96 * t))
    for row in range(rows):
        for col in range(cols):
            a = row * (cols + 1) + col
            if side == 1:
                faces.append((a, a + 1, a + cols + 2, a + cols + 1))
            else:
                faces.append((a + cols + 1, a + cols + 2, a + 1, a))
    mesh = bpy.data.meshes.new(f"InnerEar_{suffix}_Mesh")
    mesh.from_pydata(vertices, [], faces)
    mesh.update()
    obj = bpy.data.objects.new(f"InnerEar_{suffix}", mesh)
    scene.collection.objects.link(obj)
    register(obj, f"InnerEar_{suffix}", PINK)
    obj["ear_weights"] = True
    solidify = obj.modifiers.new("Inner ear thickness", "SOLIDIFY")
    solidify.thickness = 0.002
    bpy.context.view_layer.objects.active = obj
    bpy.ops.object.modifier_apply(modifier=solidify.name)
    return obj


ears = [build_outer_ear(1, "L"), build_outer_ear(-1, "R"), build_inner_ear(1, "L"), build_inner_ear(-1, "R")]


def head_front_y(x, z, protrude=0.012):
    rx, ry = profile_at(z)
    return -ry * math.sqrt(max(0.02, 1.0 - (x / max(rx, 0.01)) ** 2)) - protrude


def face_patch(name, cx, cz, rx, rz, mat):
    # Conform a shallow colored oval to the curved face, no floating decals.
    vertices = [(cx, head_front_y(cx, cz, 0.019), cz)]
    rings, cols = 6, 48
    for ring in range(1, rings + 1):
        for col in range(cols):
            angle = math.tau * col / cols
            x = cx + rx * ring / rings * math.cos(angle)
            z = cz + rz * ring / rings * math.sin(angle)
            vertices.append((x, head_front_y(x, z, 0.019), z))
    faces = [(0, 1 + col, 1 + (col + 1) % cols) for col in range(cols)]
    for ring in range(rings - 1):
        for col in range(cols):
            a = 1 + ring * cols + col
            b = 1 + ring * cols + (col + 1) % cols
            faces.append((a, a + cols, b + cols, b))
    mesh = bpy.data.meshes.new(name + "Mesh")
    mesh.from_pydata(vertices, [], faces)
    mesh.update()
    obj = bpy.data.objects.new(name, mesh)
    scene.collection.objects.link(obj)
    return register(obj, name, mat)


def stroke(name, points, radius, mat=INK):
    curve = bpy.data.curves.new(name, "CURVE")
    curve.dimensions = "3D"
    curve.bevel_depth = radius
    curve.bevel_resolution = 3
    curve.resolution_u = 16
    spline = curve.splines.new("BEZIER")
    spline.bezier_points.add(len(points) - 1)
    for point, (x, z) in zip(spline.bezier_points, points):
        point.co = (x, head_front_y(x, z, 0.032), z)
        point.handle_left_type = point.handle_right_type = "AUTO"
    obj = bpy.data.objects.new(name, curve)
    scene.collection.objects.link(obj)
    select_only([obj])
    bpy.ops.object.convert(target="MESH")
    return register(bpy.context.object, name, mat)


# Single-primitive eye meshes with vertex colors preserve the runtime morph names.
eye_color_node = WHITE.node_tree.nodes.new("ShaderNodeVertexColor")
eye_color_node.layer_name = "EyeColor"
white_principled = next((n for n in WHITE.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None)
white_base = next((s for s in white_principled.inputs if s.identifier == "Base Color"), None)
WHITE.node_tree.links.new(eye_color_node.outputs["Color"], white_base)
eye_glints = {}
eyes = []
for side, suffix in [(1, "L"), (-1, "R")]:
    cx, cz = side * 0.33, 1.60
    cy = head_front_y(cx, cz, 0.022)
    eye = uv_sphere(f"Eye_{suffix}", (cx, cy, cz), (0.104, 0.040, 0.104), INK, 32, 24)
    glint_a = uv_sphere("HighlightA", (cx - 0.027, cy - 0.039, cz + 0.032), (0.028, 0.012, 0.023), WHITE, 20, 12)
    glint_b = uv_sphere("HighlightB", (cx + 0.023, cy - 0.041, cz - 0.025), (0.012, 0.008, 0.010), WHITE, 16, 12)
    select_only([eye, glint_a, glint_b])
    bpy.ops.object.join()
    eye_glints[eye.name] = {i for p in eye.data.polygons if eye.data.materials[p.material_index] == WHITE for i in p.vertices}
    color = eye.data.color_attributes.new(name="EyeColor", type="FLOAT_COLOR", domain="CORNER")
    for polygon in eye.data.polygons:
        white = eye.data.materials[polygon.material_index] == WHITE
        rgb = 1.0 if white else linear_channel(0.065)
        for loop_index in polygon.loop_indices:
            color.data[loop_index].color = (rgb, rgb, rgb, 1)
        polygon.material_index = 0
    eye.data.materials.clear()
    eye.data.materials.append(WHITE)
    eyes.append(eye)

brows, cheek_marks = [], []
for side, suffix in [(1, "L"), (-1, "R")]:
    brows.append(stroke(f"Brow_{suffix}", [(side * x, z) for x, z in [(0.24, 2.105), (0.39, 2.10), (0.57, 1.98), (0.67, 1.79), (0.69, 1.67)]], 0.021))
    cheek_marks.append(face_patch(f"Blush_{suffix}", side * 0.63, 1.40, 0.19, 0.115, PINK))
    for index in range(4):
        x = side * 0.63 + (index - 1.5) * 0.068
        cheek_marks.append(stroke(f"Cheek_{suffix}_{index + 1}", [(x - 0.016, 1.365), (x + 0.016, 1.425)], 0.011))
# v3 fluffy tail: a cluster of overlapping lobes joined into one mesh so the
# rig/export pipeline still sees a single "Tail" object. Position follows the
# three-view reference: behind the body, low, peeking between the feet.
tail_center = (0, 0.42, 0.46)
tail_lobes = [
    uv_sphere("TailCore", tail_center, (0.145, 0.15, 0.145), TAIL_WHITE, 20, 14),
]
for i in range(9):
    angle = math.tau * i / 9
    radius = 0.11 + 0.018 * (i % 3)
    lobe = uv_sphere(
        f"TailPuff_{i}",
        (radius * math.cos(angle), tail_center[1] + 0.03 * math.sin(angle), tail_center[2] + radius * math.sin(angle) * 0.85),
        (0.082, 0.085, 0.082), TAIL_WHITE, 16, 12,
    )
    tail_lobes.append(lobe)
select_only(tail_lobes)
bpy.ops.object.join()
tail = bpy.context.object
tail.name = "Tail"


def mouth_path(kind="neutral", samples=48):
    base_z = 1.33
    if kind == "neutral":
        # Tiny omega with the characteristic hanging hooked lower lip.
        # v4: the hook segment is mirrored horizontally vs v3 — it now hangs
        # from the left of centre and curls to the RIGHT, matching the user's
        # reference. Topology (point count/order) is unchanged from v3 so the
        # 11 morph targets keep their exact vertex correspondence.
        controls = [(-0.105, 0.025), (-0.078, -0.035), (-0.040, -0.042),
                    (0, -0.005), (0.040, -0.042), (0.078, -0.035), (0.105, 0.025),
                    (0.078, -0.035), (-0.017, -0.048), (-0.017, -0.115),
                    (0.012, -0.145), (0.041, -0.126), (0.012, -0.158),
                    (-0.028, -0.145), (-0.035, -0.112), (-0.017, -0.048),
                    (0, -0.005), (-0.040, -0.042), (-0.078, -0.035)]
        # Arc-length sampling keeps the 48-vertex-path morph topology stable.
        chain = [Vector((x, base_z + z)) for x, z in controls]
        chain.append(chain[0])
        lengths = [(b - a).length for a, b in zip(chain, chain[1:])]
        total = sum(lengths)
        points = []
        for i in range(samples):
            distance = i * total / samples
            for j, length in enumerate(lengths):
                if distance <= length:
                    points.append(tuple(chain[j].lerp(chain[j + 1], distance / max(length, 1e-8))))
                    break
                distance -= length
        return points
    shapes = {
        "happy": (0.105, 0.087),
        "excited": (0.118, 0.10),
        "aa": (0.080, 0.11),
        "ih": (0.105, 0.052),
        "ou": (0.052, 0.082),
        "ee": (0.115, 0.037),
        "oh": (0.073, 0.09),
        "surprised": (0.068, 0.105),
        "sleepy": (0.055, 0.005),
        "angry": (0.095, 0.015),
        "sad": (0.075, 0.025),
    }
    width, height = shapes.get(kind, shapes["aa"])
    points = []
    for i in range(samples):
        angle = math.tau * i / samples
        x = width * math.sin(angle)
        z = base_z + height * math.cos(angle)
        if kind == "happy":
            z += 0.035 * abs(x / width)
        elif kind == "sad":
            z -= 0.045 * abs(x / width)
        elif kind == "angry":
            z += 0.20 * x
        points.append((x, z))
    return points


def mouth_geometry(kind):
    path = mouth_path(kind)
    vertices = []
    sides = 8
    radius = 0.013 if kind in {"neutral", "sleepy", "sad", "angry"} else 0.014
    for index, (x, z) in enumerate(path):
        prev = Vector(path[(index - 1) % len(path)])
        nxt = Vector(path[(index + 1) % len(path)])
        tangent = (nxt - prev).normalized()
        normal = Vector((-tangent.y, tangent.x))
        for side in range(sides):
            angle = math.tau * side / sides
            offset = radius * math.cos(angle)
            vx, vz = x + normal.x * offset, z + normal.y * offset
            vertices.append((vx, head_front_y(vx, vz, 0.027) - radius * math.sin(angle), vz))
    return vertices


mesh = bpy.data.meshes.new("Mouth_Mesh")
mesh.from_pydata(mouth_geometry("neutral"), [], [
    (row * 8 + col, row * 8 + (col + 1) % 8, ((row + 1) % 48) * 8 + (col + 1) % 8, ((row + 1) % 48) * 8 + col)
    for row in range(48) for col in range(8)
])
mesh.update()
mouth = bpy.data.objects.new("Mouth", mesh)
scene.collection.objects.link(mouth)
register(mouth, "Mouth", INK)

# Save M1 editable blockout with all primitives still separate.
bpy.ops.wm.save_as_mainfile(filepath=str(SOURCE / "usagi_blockout.blend"))

# Fuse body/head/limbs for a clean continuous silhouette, then smooth normals.
select_only(body_parts)
bpy.ops.object.join()
body = bpy.context.object
body.name = "UsagiBody"
created = [body] + ears + eyes + brows + cheek_marks + [mouth, tail]
remesh = body.modifiers.new("Continuous rounded body", "REMESH")
remesh.mode = "VOXEL"
remesh.voxel_size = 0.025
remesh.use_smooth_shade = True
bpy.ops.object.modifier_apply(modifier=remesh.name)
smooth = body.modifiers.new("Surface relaxation", "SMOOTH")
smooth.factor = 0.68
smooth.iterations = 4
bpy.ops.object.modifier_apply(modifier=smooth.name)
for face in body.data.polygons:
    face.use_smooth = True
bpy.ops.wm.save_as_mainfile(filepath=str(SOURCE / "usagi_base.blend"))


def add_key_from_vertices(obj, name, coordinates):
    key = obj.shape_key_add(name=name)
    for point, coordinate in zip(key.data, coordinates):
        point.co = coordinate
    return key


# M2 independent eye Shape Keys.
for eye in eyes:
    center_x = 0.33 if eye.name.endswith("_L") else -0.33
    center_z = 1.60
    base = [v.co.copy() for v in eye.data.vertices]
    white_vertices = eye_glints[eye.name]
    eye.shape_key_add(name="Basis")
    for name in ["blink", "happy", "surprised", "sleepy", "angry", "excited"]:
        coordinates = []
        for vertex_index, vertex in enumerate(base):
            x, y, z = vertex.x, vertex.y, vertex.z
            dx, dz = x - center_x, z - center_z
            if name in {"blink", "happy"}:
                z = center_z + dz * 0.07 + (abs(dx) * 0.32 if name == "happy" else 0)
                y -= 0.005
            elif name == "sleepy":
                z = center_z + dz * 0.13 - dx * 0.18
                y -= 0.004
            elif name == "surprised":
                x = center_x + dx * 1.22
                z = center_z + dz * 1.23
            elif name == "angry":
                z = center_z + dz * 0.72 - dx * (0.20 if eye.name.endswith("_L") else -0.20)
            elif name == "excited":
                x = center_x + dx * 1.08
                z = center_z + dz * 1.10
            if vertex_index in white_vertices and name in {"blink", "happy", "sleepy"}:
                y += 0.075  # Hide glints behind the closed eyelid.
            coordinates.append((x, y, z))
        add_key_from_vertices(eye, name, coordinates)

mouth.shape_key_add(name="Basis")
for name in ["happy", "angry", "sad", "surprised", "sleepy", "excited", "aa", "ih", "ou", "ee", "oh"]:
    add_key_from_vertices(mouth, name, mouth_geometry(name))

# M2 standard-compatible naming without humanizing the character proportions.
arm_data = bpy.data.armatures.new("UsagiRig")
armature = bpy.data.objects.new("UsagiRig", arm_data)
scene.collection.objects.link(armature)
armature.show_in_front = True
armature.display_type = "WIRE"
select_only([armature])
bpy.ops.object.mode_set(mode="EDIT")


def add_bone(name, head, tail, parent=None):
    bone = arm_data.edit_bones.new(name)
    bone.head, bone.tail = head, tail
    bone.use_deform = True
    if parent:
        bone.parent = arm_data.edit_bones[parent]
    return bone


add_bone("UsagiRoot", (0, 0, 0.05), (0, 0, 0.32))
add_bone("BodyRoot", (0, 0, 0.32), (0, 0, 1.06), "UsagiRoot")
add_bone("Chest", (0, 0, 1.06), (0, 0, 1.25), "BodyRoot")
add_bone("Neck", (0, 0, 1.25), (0, 0, 1.40), "Chest")
add_bone("Head", (0, 0, 1.40), (0, 0, 2.20), "Neck")
for side, suffix in [(1, "L"), (-1, "R")]:
    add_bone(f"Ear_{suffix}_Base", (side * 0.120, 0, 2.24), (side * 0.125, 0, 2.56), "Head")
    add_bone(f"Ear_{suffix}_Mid", (side * 0.125, 0, 2.56), (side * 0.130, 0, 2.88), f"Ear_{suffix}_Base")
    add_bone(f"Ear_{suffix}_Tip", (side * 0.130, 0, 2.88), (side * 0.135, 0, 3.20), f"Ear_{suffix}_Mid")
    add_bone(f"Arm_{suffix}", (side * 0.76, 0, 0.88), (side * 0.84, 0, 0.77), "Chest")
    add_bone(f"Forearm_{suffix}", (side * 0.84, 0, 0.77), (side * 0.92, -0.02, 0.68), f"Arm_{suffix}")
    add_bone(f"Hand_{suffix}", (side * 0.92, -0.02, 0.68), (side * 0.96, -0.02, 0.60), f"Forearm_{suffix}")
    add_bone(f"Leg_{suffix}", (side * 0.27, 0, 0.48), (side * 0.28, 0, 0.28), "UsagiRoot")
    add_bone(f"Shin_{suffix}", (side * 0.28, 0, 0.28), (side * 0.30, -0.04, 0.15), f"Leg_{suffix}")
    add_bone(f"Foot_{suffix}", (side * 0.30, -0.04, 0.15), (side * 0.30, -0.25, 0.11), f"Shin_{suffix}")
bpy.ops.object.mode_set(mode="OBJECT")


def add_normalized_weight(groups, index, bone_name, value):
    if value > 0.00001:
        groups.setdefault(bone_name, []).append((index, float(value)))


def apply_weights(obj, label=None):
    bone_names = [bone.name for bone in arm_data.bones]
    groups = {name: obj.vertex_groups.new(name=name) for name in bone_names}
    for vertex in obj.data.vertices:
        x, z = vertex.co.x, vertex.co.z
        if obj.get("ear_weights"):
            t = (z - 2.24) / 0.96
            for level, weight in ear_weights(t):
                groups[f"Ear_{label}_{level}"].add([vertex.index], float(weight), "REPLACE")
            continue
        if obj is not body:
            parent_bone = "BodyRoot" if obj is tail else "Head"
            groups[parent_bone].add([vertex.index], 1.0, "REPLACE")
            continue
        weights = {}
        # The complete face must follow the same bone as its ink/cheeks.
        # Blending across the mouth made facial patches intersect animated skin.
        head_weight = smoothstep((z - 0.85) / 0.30)
        if head_weight > 0:
            weights["Head"] = head_weight
            weights["BodyRoot"] = 1.0 - head_weight
        else:
            weights["BodyRoot"] = 1.0
        for side, suffix in [(1, "L"), (-1, "R")]:
            if x * side <= 0:
                continue
            axial = abs(x)
            arm_influence = smoothstep((axial - 0.78) / 0.12) * smoothstep((z - 0.48) / 0.15) * smoothstep((0.96 - z) / 0.16)
            if arm_influence > 0:
                lower = smoothstep((0.96 - z) / 0.22)
                for key in list(weights):
                    weights[key] *= 1 - arm_influence
                weights[f"Arm_{suffix}"] = arm_influence * (1 - lower)
                weights[f"Forearm_{suffix}"] = arm_influence * lower
            leg_influence = smoothstep((0.24 - z) / 0.15) * smoothstep((axial - 0.12) / 0.08)
            if leg_influence > 0:
                for key in list(weights):
                    weights[key] *= 1 - leg_influence
                foot_weight = smoothstep((0.26 - z) / 0.12)
                lower_weight = smoothstep((0.40 - z) / 0.18) * (1 - foot_weight)
                weights[f"Leg_{suffix}"] = leg_influence * (1 - lower_weight - foot_weight)
                weights[f"Shin_{suffix}"] = leg_influence * lower_weight
                weights[f"Foot_{suffix}"] = leg_influence * foot_weight
        groups_for_vertex = {name: weight for name, weight in weights.items() if weight > 0.00001}
        total = sum(groups_for_vertex.values())
        for name, weight in groups_for_vertex.items():
            groups[name].add([vertex.index], float(weight / total), "REPLACE")
    modifier = obj.modifiers.new("Usagi armature deformation", "ARMATURE")
    modifier.object = armature
    modifier.use_deform_preserve_volume = True
    obj.parent = armature


apply_weights(body)
for ear in ears:
    apply_weights(ear, "L" if ear.name.endswith("_L") else "R")
for face_part in [*eyes, *brows, *cheek_marks, mouth, tail]:
    apply_weights(face_part)

armature["character"] = "Usagi / 乌萨奇 (personal fan art)"
armature["asset_version"] = "3.0.0"
armature["coordinate_note"] = "Blender Z-up, front=-Y; glTF Y-up, front=+Z; height 3.20 design units"
armature["runtime_ear_bones"] = "Ear_L_Base,Ear_L_Mid,Ear_L_Tip,Ear_R_Base,Ear_R_Mid,Ear_R_Tip"

# M3 export only the character, never the preview lights and camera.
# Shape key values must be zero, otherwise Blender writes them into
# mesh.weights and three.js starts with every morph fully applied.
for part in [*eyes, mouth]:
    if part.data.shape_keys:
        for key in part.data.shape_keys.key_blocks:
            key.value = 0.0
export_objects = [armature, body, *ears, *eyes, *brows, *cheek_marks, mouth, tail]
select_only(export_objects)
bpy.ops.export_scene.gltf(
    filepath=str(EXPORT / "usagi.glb"),
    export_format="GLB",
    use_selection=True,
    export_animations=False,
    export_skins=True,
    export_morph=True,
    export_morph_normal=False,
    export_morph_tangent=False,
    export_cameras=False,
    export_lights=False,
    export_yup=True,
    export_extras=True,
    export_def_bones=True,
    export_apply=False,
)

# Studio setup is saved only in .blend, not exported to the runtime model.
def point_at(obj, target):
    direction = Vector(target) - obj.location
    obj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()


def add_area(name, location, energy, size, target=(0, 0, 1.5)):
    data = bpy.data.lights.new(name, "AREA")
    data.energy, data.shape, data.size = energy, "DISK", size
    obj = bpy.data.objects.new(name, data)
    scene.collection.objects.link(obj)
    obj.location = location
    point_at(obj, target)


world = bpy.data.worlds.new("UsagiStudioWorld") if not bpy.data.worlds else bpy.data.worlds[0]
scene.world = world
world.use_nodes = True
world.node_tree.nodes.get("Background").inputs["Color"].default_value = (0.72, 0.78, 0.90, 1)
# v2-b1: softer, flatter key light. The old 500W/4.0 key from high above cast
# a strong AO band under the chin/belly; enlarging it and trimming energy
# spreads the gradient, while a stronger low fill lifts the belly shadow.
# Ambient is kept (not disabled) so silhouette reads without any outline.
world.node_tree.nodes.get("Background").inputs["Strength"].default_value = 0.6
add_area("KeySoftbox", (-3.5, -4.5, 6), 340, 6.0)
add_area("FillSoftbox", (4.0, -2.5, 3.0), 420, 5.0)
add_area("BellyFill", (0.0, -5.0, 0.9), 150, 4.0, target=(0, 0, 0.9))
add_area("EarRim", (0.5, 3.0, 5.0), 380, 3.5)
camera_data = bpy.data.cameras.new("UsagiPreviewCamera")
camera = bpy.data.objects.new("UsagiPreviewCamera", camera_data)
scene.collection.objects.link(camera)
scene.camera = camera
camera_data.type = "ORTHO"
camera_data.ortho_scale = 3.75


def render_view(name, location, target=(0, 0, 1.60), scale=3.75, resolution=(720, 900)):
    camera.location = location
    point_at(camera, target)
    camera_data.ortho_scale = scale
    scene.render.resolution_x, scene.render.resolution_y = resolution
    scene.render.filepath = str(RENDERS / f"{name}.png")
    bpy.ops.render.render(write_still=True)


def clear_expression_values():
    for part in [*eyes, mouth]:
        for key in part.data.shape_keys.key_blocks:
            key.value = 0.0


# v2: force a strict neutral baseline BEFORE any render — zero every morph,
# reset every bone to rest. This replaces the old Listening/active pose.
for bone in armature.pose.bones:
    bone.rotation_mode = "XYZ"
    bone.rotation_euler = (0, 0, 0)
    bone.location = (0, 0, 0)
    bone.scale = (1, 1, 1)
clear_expression_values()

if not SKIP_RENDERS:
    # Neutral-basis three-view outputs required by the v2 brief.
    render_view("preview-front", (0, -8, 1.60))
    render_view("preview-45deg", (5.66, -5.66, 2.20))
    render_view("preview-side", (8, -0.001, 1.60))
    for name, location in [("front", (0, -8, 1.60)), ("side", (8, -0.001, 1.60)), ("back", (0, 8, 1.60)), ("three-quarter", (4.5, -8, 3.0))]:
        render_view(name, location)
    for name in ["blink", "happy", "surprised", "sleepy", "angry"]:
        clear_expression_values()
        for eye in eyes:
            eye.data.shape_keys.key_blocks[name].value = 1.0
        if name in mouth.data.shape_keys.key_blocks:
            mouth.data.shape_keys.key_blocks[name].value = 1.0
        render_view(name, (0, -8, 1.70), target=(0, 0, 1.70), scale=1.35, resolution=(640, 640))
        (RENDERS / f"{name}.png").replace(EXPRESSIONS / f"{name}.png")
    clear_expression_values()
    render_view("front", (0, -8, 1.60))

# Explicit neutral pose for both source project and future exports.
for bone in armature.pose.bones:
    bone.rotation_mode = "XYZ"
    bone.rotation_euler = (0, 0, 0)
clear_expression_values()

bones = [{"name": bone.name, "parent": bone.parent.name if bone.parent else None, "head": list(bone.head_local), "tail": list(bone.tail_local)} for bone in arm_data.bones]
morph_targets = {obj.name: [key.name for key in obj.data.shape_keys.key_blocks if key.name != "Basis"] for obj in [*eyes, mouth]}
report = {
    "asset": "Usagi personal fan art",
    "version": "3.0.0",
    "blenderVersion": bpy.app.version_string,
    "objects": [{"name": obj.name, "type": obj.type, "vertices": len(obj.data.vertices) if obj.type == "MESH" else None, "polygons": len(obj.data.polygons) if obj.type == "MESH" else None} for obj in export_objects],
    "totalMeshVertices": sum(len(obj.data.vertices) for obj in export_objects if obj.type == "MESH"),
    "totalMeshPolygons": sum(len(obj.data.polygons) for obj in export_objects if obj.type == "MESH"),
    "bones": bones,
    "morphTargets": morph_targets,
    "materials": [YELLOW.name, PINK.name, INK.name, WHITE.name, TAIL_WHITE.name],
    "visualReference": "reference/user-reference.png + three-view reference (user supplied, local comparison only)",
    "palette": {"body": "#FFF0C3", "pink": "#F5B7C7", "ink": "#191713", "tail": "#FFFFFF"},
    "externalTextures": [],
    "frontBlender": "-Y",
    "upBlender": "+Z",
    "designHeight": 3.20,
    "exports": ["export/usagi.glb"],
}
(VALIDATION / "blender-asset.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")

for file_name in ["usagi_rigged.blend", "usagi.blend"]:
    bpy.ops.wm.save_as_mainfile(filepath=str(SOURCE / file_name))

print("USAGI_ASSET_BUILD_OK")
print(json.dumps({"blender": bpy.app.version_string, "vertices": report["totalMeshVertices"], "polygons": report["totalMeshPolygons"], "bones": len(bones), "morphTargets": morph_targets, "renders": not SKIP_RENDERS}, ensure_ascii=False))
