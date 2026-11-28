"""Build an editable, rigged Usagi fan-art model and export a GLB.

Usage:
  blender --background --python source/create_usagi.py
  blender --background --python source/create_usagi.py -- --skip-renders

Blender 5.x. No third-party add-ons or external textures are required.
All mesh coordinates are in Blender design units, Z-up, front=-Y.

v2.2 (surface quality):
  * the silhouette is now sampled from a C2 natural cubic spline, so the body has
    no curvature jumps between profile knots;
  * the body/limb fusion is remeshed at a finer voxel size and relaxed with a
    real smoothing pass, which removes voxel terracing and the hard crease where
    the flippers and feet meet the torso;
  * ears are lofted with a C2 radius spline and closed with rounded caps instead
    of flat n-gon caps, so their outline and shading no longer read as low-poly;
  * the inner ear is a patch that hugs the ear surface (the old Solidify rim made
    a 90 degrees crease that showed up as a hard pink edge);
  * eyes keep a single vertex-coloured mesh, but the highlights are now discs
    conforming to the eyeball instead of spheres intersecting it;
  * all face ink (brows, cheek marks, mouth) is drawn as dome-shaped bands that
    hug the skin. Beveled tube curves left a seam and an open hole at each end,
    8-sided mouths and 10-sided brows were visible facets.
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

# --- surface quality knobs -------------------------------------------------
BODY_VOXEL_SIZE = 0.018
BODY_SMOOTH_FACTOR = 1.0
BODY_SMOOTH_ITERATIONS = 45
BODY_LOFT_ROWS = 200
BODY_LOFT_COLS = 120
EAR_ROWS = 56
EAR_COLS = 40
EAR_INNER_ROWS = 32
EAR_INNER_COLS = 24
EYE_SEGMENTS = 48
EYE_RINGS = 32
TAIL_SEGMENTS = 44
TAIL_RINGS = 30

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
def world_background(world):
    """`Background` shader of a world, looked up by node type.

    Node *names* are localised by Blender's UI language (a zh_CN install calls it
    "鑳屾櫙"), so name lookups only work on an English UI. Types are stable.
    """
    if world.node_tree is None:
        world.use_nodes = True
    node = next((item for item in world.node_tree.nodes if item.type == "BACKGROUND"), None)
    if node is None:
        node = world.node_tree.nodes.new("ShaderNodeBackground")
        output = next((item for item in world.node_tree.nodes if item.type == "OUTPUT_WORLD"), None)
        if output is None:
            output = world.node_tree.nodes.new("ShaderNodeOutputWorld")
        world.node_tree.links.new(node.outputs["Background"], output.inputs["Surface"])
    return node


scene.world.use_nodes = True
background = world_background(scene.world)
background.inputs["Color"].default_value = (1, 1, 1, 1)
background.inputs["Strength"].default_value = 0.45
# Standard preserves the reference's pale yellow instead of AgX's grey cast.
scene.view_settings.view_transform = "Standard"
scene.view_settings.look = "None"
scene.view_settings.exposure = -1.0
scene.view_settings.gamma = 1


def linear_channel(value):
    return value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4


def principled_node(mat):
    """Principled BSDF of a material, looked up by node type (names are localised)."""
    tree = mat.node_tree
    if tree is None:
        mat.use_nodes = True
        tree = mat.node_tree
    node = next((item for item in tree.nodes if item.type == "BSDF_PRINCIPLED"), None)
    if node is None:
        node = tree.nodes.new("ShaderNodeBsdfPrincipled")
        output = next((item for item in tree.nodes if item.type == "OUTPUT_MATERIAL"), None)
        if output is None:
            output = tree.nodes.new("ShaderNodeOutputMaterial")
        tree.links.new(node.outputs["BSDF"], output.inputs["Surface"])
    return node


def material(name, hex_color, roughness=0.78):
    rgb = [int(hex_color[i:i + 2], 16) / 255.0 for i in (1, 3, 5)]
    mat = bpy.data.materials.new(name)
    mat.diffuse_color = (*[linear_channel(v) for v in rgb], 1)
    principled = principled_node(mat)
    principled.inputs["Base Color"].default_value = mat.diffuse_color
    principled.inputs["Roughness"].default_value = roughness
    principled.inputs["Specular IOR Level"].default_value = 0.28
    return mat


# v2: sampled visually from the user-supplied illustration, not official colors.
YELLOW = material("UsagiYellow", "#FFF0C3")
PINK = material("InnerEarPink", "#F5B7C7", 0.9)
INK = material("FaceInk", "#191713", 0.9)
WHITE = material("EyeHighlight", "#FFFFFF", 0.9)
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


def shade_smooth(obj):
    if obj.type != "MESH":
        return
    for polygon in obj.data.polygons:
        polygon.use_smooth = True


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


class NaturalSpline:
    """Natural cubic spline through (x, y) knots: C2 continuous.

    The v2 silhouette used a non-uniform Hermite chain, which is only C1: every
    profile knot carried a curvature jump that showed up as a faint ridge once
    the surface was shaded smoothly. A natural spline removes those ridges while
    still passing exactly through the frozen design knots.
    """

    def __init__(self, xs, ys):
        self.xs = [float(x) for x in xs]
        self.ys = [float(y) for y in ys]
        n = len(self.xs)
        h = [self.xs[i + 1] - self.xs[i] for i in range(n - 1)]
        alpha = [0.0] * n
        for i in range(1, n - 1):
            alpha[i] = 3.0 / h[i] * (self.ys[i + 1] - self.ys[i]) - 3.0 / h[i - 1] * (self.ys[i] - self.ys[i - 1])
        lower = [1.0] + [0.0] * (n - 1)
        mu = [0.0] * n
        z = [0.0] * n
        for i in range(1, n - 1):
            lower[i] = 2.0 * (self.xs[i + 1] - self.xs[i - 1]) - h[i - 1] * mu[i - 1]
            mu[i] = h[i] / lower[i]
            z[i] = (alpha[i] - h[i - 1] * z[i - 1]) / lower[i]
        lower[-1] = 1.0
        z[-1] = 0.0
        c = [0.0] * n
        b = [0.0] * n
        d = [0.0] * n
        for j in range(n - 2, -1, -1):
            c[j] = z[j] - mu[j] * c[j + 1]
            b[j] = (self.ys[j + 1] - self.ys[j]) / h[j] - h[j] * (c[j + 1] + 2.0 * c[j]) / 3.0
            d[j] = (c[j + 1] - c[j]) / (3.0 * h[j])
        self.h, self.b, self.c, self.d = h, b, c, d

    def __call__(self, x):
        xs = self.xs
        if x <= xs[0]:
            return self.ys[0]
        if x >= xs[-1]:
            return self.ys[-1]
        low, high = 0, len(xs) - 1
        while high - low > 1:
            middle = (low + high) // 2
            if xs[middle] <= x:
                low = middle
            else:
                high = middle
        i = low
        t = x - xs[i]
        return self.ys[i] + self.b[i] * t + self.c[i] * t ** 2 + self.d[i] * t ** 3


# A single continuous pear-shaped surface: no separate bobble-head/neck.
# (z, half-width, half-depth), traced from the user's front silhouette.
PROFILE = [
    (0.16, 0.03, 0.03), (0.20, 0.39, 0.23), (0.28, 0.55, 0.31),
    (0.43, 0.68, 0.37), (0.65, 0.76, 0.41), (0.86, 0.82, 0.43),
    (1.04, 0.97, 0.46), (1.28, 1.075, 0.49), (1.50, 1.10, 0.50),
    (1.74, 1.045, 0.48), (1.94, 0.93, 0.43), (2.12, 0.75, 0.35),
    (2.26, 0.48, 0.24), (2.32, 0.22, 0.13), (2.34, 0.003, 0.003),
]
PROFILE_X = NaturalSpline([knot[0] for knot in PROFILE], [knot[1] for knot in PROFILE])
PROFILE_Y = NaturalSpline([knot[0] for knot in PROFILE], [knot[2] for knot in PROFILE])


def profile_at(z):
    return max(0.003, PROFILE_X(z)), max(0.003, PROFILE_Y(z))


def build_body():
    vertices, faces = [], []
    rows, cols = BODY_LOFT_ROWS, BODY_LOFT_COLS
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
# Hip mass: without it the loft's pointed bottom tip (z=0.16, radius 0.03) stays
# visible as a small dangling nub between the two legs once the mesh is remeshed
# and smoothed. The hip buries that tip and gives the lower body a rounded seat.
body_parts.append(uv_sphere("Hip", (0, 0, 0.250), (0.320, 0.270, 0.125), YELLOW, 32, 24))
for side, suffix in [(1, "L"), (-1, "R")]:
    # Tiny diagonal flippers and peg-like feet, not humanoid arms/shoes.
    body_parts.append(uv_sphere(f"Arm_{suffix}", (side * 0.845, -0.015, 0.73), (0.085, 0.13, 0.22), YELLOW, 32, 24, (0, side * -0.68, 0)))
    body_parts.append(uv_sphere(f"Leg_{suffix}", (side * 0.28, 0, 0.18), (0.085, 0.14, 0.18), YELLOW, 32, 24))
    body_parts.append(uv_sphere(f"Foot_{suffix}", (side * 0.28, -0.025, 0.075), (0.078, 0.15, 0.075), YELLOW, 32, 24))


def hermite_path(points, closed=False, steps=14):
    """Dense Catmull-Rom polyline through the control points (C1, no corners)."""
    pts = [Vector(point) for point in points]
    count = len(pts)
    if count == 1:
        return pts
    result = []
    segments = count if closed else count - 1
    for index in range(segments):
        p1 = pts[index % count]
        p2 = pts[(index + 1) % count]
        p0 = pts[(index - 1) % count] if closed else pts[max(0, index - 1)]
        p3 = pts[(index + 2) % count] if closed else pts[min(count - 1, index + 2)]
        for step in range(steps):
            t = step / steps
            t2, t3 = t * t, t * t * t
            result.append(0.5 * (2.0 * p1 + (-p0 + p2) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
                                 + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3))
    if not closed:
        result.append(pts[-1])
    return result


def resample(points, count, closed=False):
    """Equal arc-length resampling: keeps stroke width uniform along a curve."""
    polyline = list(points) + ([points[0]] if closed else [])
    lengths = [(b - a).length for a, b in zip(polyline, polyline[1:])]
    total = sum(lengths)
    if total <= 1e-9:
        return [polyline[0]] * count
    step = total / count
    result, segment, consumed = [], 0, 0.0
    for index in range(count):
        target = index * step
        while segment < len(lengths) - 1 and consumed + lengths[segment] < target:
            consumed += lengths[segment]
            segment += 1
        local = (target - consumed) / max(lengths[segment], 1e-9)
        result.append(polyline[segment].lerp(polyline[segment + 1], clamp(local)))
    return result


def ear_ring(t):
    return max(0.0008, EAR_RADIUS_X(t)), max(0.0008, EAR_RADIUS_Y(t))


# Rounded root cap: the sqrt profile drops the radius to zero with a zero slope at
# the seam, so the loft closes with a pole instead of a flat n-gon cap. The axial
# length of the cap has to be about equal to the ear radius, otherwise the squashed
# dome turns into a nipple at the pole. The tip needs no cap: the radius spline
# already tapers to 0.004 there, so its pole fan is smaller than a pixel.
EAR_ROOT_CAP = 0.11
EAR_TIP_CAP = 0.02


def cap_scale(t):
    if t < EAR_ROOT_CAP:
        return math.sqrt(max(0.0, 1.0 - ((EAR_ROOT_CAP - t) / EAR_ROOT_CAP) ** 2))
    if t > 1.0 - EAR_TIP_CAP:
        return math.sqrt(max(0.0, 1.0 - ((t - (1.0 - EAR_TIP_CAP)) / EAR_TIP_CAP) ** 2))
    return 1.0


def ear_row_parameter(row, rows):
    """Cosine spacing: fine rings at both caps, coarse along the straight shaft."""
    return 0.5 - 0.5 * math.cos(math.pi * row / rows)


EAR_SAMPLES = [
    (0.00, 0.100, 0.072),
    (0.12, 0.112, 0.082),
    (0.35, 0.120, 0.085),
    (0.62, 0.115, 0.082),
    (0.85, 0.102, 0.075),
    (0.96, 0.065, 0.050),
    (1.00, 0.004, 0.004),
]
EAR_RADIUS_X = NaturalSpline([s[0] for s in EAR_SAMPLES], [s[1] for s in EAR_SAMPLES])
EAR_RADIUS_Y = NaturalSpline([s[0] for s in EAR_SAMPLES], [s[2] for s in EAR_SAMPLES])
EAR_BASE_Z = 2.24
EAR_LENGTH = 0.96
# Ear centres: the reference keeps a clear gap between the two ears. At 0.120 the
# outer silhouettes touch along most of the ear and the character reads as one blob.
EAR_CENTER_X = 0.145


def ear_axis(t):
    return EAR_CENTER_X + 0.015 * t, EAR_BASE_Z + EAR_LENGTH * t


def ear_surface(t, lateral):
    """Point on the front half of the ear at height t and lateral fraction."""
    rx, ry = ear_ring(t)
    rx, ry = rx * cap_scale(t), ry * cap_scale(t)
    center_x, z = ear_axis(t)
    y = -ry * math.sqrt(max(0.0, 1.0 - clamp(abs(lateral)) ** 2))
    return center_x + rx * lateral, y, z


def ear_weights(t):
    segment = clamp(t) * 2.0
    if segment <= 1.0:
        return (("Base", 1.0 - segment), ("Mid", segment))
    return (("Mid", 2.0 - segment), ("Tip", segment - 1.0))


def build_outer_ear(side, suffix):
    vertices, faces = [], []
    rows, around = EAR_ROWS, EAR_COLS
    for row_index in range(rows + 1):
        t = ear_row_parameter(row_index, rows)
        rx, ry = ear_ring(t)
        scale = cap_scale(t)
        rx, ry = rx * scale, ry * scale
        center_x, z = ear_axis(t)
        for col in range(around):
            angle = math.tau * col / around
            vertices.append((side * center_x + rx * math.cos(angle), ry * math.sin(angle), z))
    for row in range(rows):
        for col in range(around):
            a = row * around + col
            b = row * around + (col + 1) % around
            faces.append((a, b, b + around, a + around))
    # Pole caps instead of flat n-gons: the end rings are already near zero radius.
    root_center = len(vertices)
    root_x, root_z = ear_axis(0.0)
    vertices.append((side * root_x, 0.0, root_z))
    tip_center = len(vertices)
    tip_x, tip_z = ear_axis(1.0)
    vertices.append((side * tip_x, 0.0, tip_z))
    for col in range(around):
        faces.append((root_center, (col + 1) % around, col))
        base = rows * around
        faces.append((tip_center, base + col, base + (col + 1) % around))
    mesh = bpy.data.meshes.new(f"Ear_{suffix}_Mesh")
    mesh.from_pydata(vertices, [], faces)
    mesh.update()
    obj = bpy.data.objects.new(f"Ear_{suffix}", mesh)
    scene.collection.objects.link(obj)
    register(obj, f"Ear_{suffix}", YELLOW)
    obj["ear_weights"] = True
    return obj


def build_inner_ear(side, suffix):
    """Pink inner ear: a decal patch that hugs the ear surface.

    v2 applied a 2 mm Solidify to this patch and got a 90 degree rim that read as
    a hard outline. A decal at a constant small lift keeps the pink area and has
    no interior crease at all; only its (invisible from the front) boundary loop
    is left.
    """
    rows, cols = EAR_INNER_ROWS, EAR_INNER_COLS
    vertices, faces = [], []
    for row in range(rows + 1):
        u = row / rows
        t = 0.055 + 0.89 * u
        patch_width = 0.76 * max(0.02, math.sin(math.pi * u)) ** 0.20
        for col in range(cols + 1):
            lateral = patch_width * (-1.0 + 2.0 * col / cols)
            x, y, z = ear_surface(t, lateral)
            vertices.append((side * x, y - 0.0018, z))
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


def face_band_vertices(path, half_width, samples, sides, lift, dome, closed, taper=0.30, base_lift=0.0009):
    """Vertices of an ink band lying on the face surface.

    A band has no tube seam, no open end hole and no self-fold. The band keeps a
    constant lift (a decal): a domed cross-section needed a skirt that dropped back
    to the skin, and that skirt was a 20+ degree crease wherever the tessellation
    crossed it. Fading the lift along the stroke was just as bad - over a short
    hatch the surface tilted ~35 degrees - so only the *width* tapers now, which
    leaves every band a parallel surface of the face.
    """
    del dome, base_lift  # kept in the signature so callers document the old shape
    center = resample(hermite_path(path, closed=closed), samples, closed=closed)
    columns = sides * 2 + 1
    vertices = []
    for index, point in enumerate(center):
        if closed:
            previous, following = center[(index - 1) % samples], center[(index + 1) % samples]
        else:
            previous, following = center[max(0, index - 1)], center[min(samples - 1, index + 1)]
        tangent = following - previous
        tangent = tangent.normalized() if tangent.length > 1e-9 else Vector((1.0, 0.0))
        across = Vector((-tangent.y, tangent.x))
        along = index / max(1, samples - 1)
        fade = 1.0 if closed else smoothstep(min(along, 1.0 - along) / taper)
        width = half_width * (0.08 + 0.92 * fade)
        for column in range(columns):
            u = -1.0 + 2.0 * column / (columns - 1)
            offset = across * (u * width)
            x, z = point.x + offset.x, point.y + offset.y
            vertices.append((x, head_front_y(x, z, lift), z))
    return vertices, columns


def face_band(name, path, half_width, mat=INK, samples=48, sides=4, lift=0.006, dome=0.004,
              closed=False, taper=0.30):
    vertices, columns = face_band_vertices(path, half_width, samples, sides, lift, dome, closed, taper)
    faces = []
    rows = len(vertices) // columns
    span = rows if closed else rows - 1
    for row in range(span):
        nxt = (row + 1) % rows
        for column in range(columns - 1):
            a = row * columns + column
            b = nxt * columns + column
            faces.append((a, a + 1, b + 1, b))
    mesh = bpy.data.meshes.new(name + "Mesh")
    mesh.from_pydata(vertices, [], faces)
    mesh.update()
    obj = bpy.data.objects.new(name, mesh)
    scene.collection.objects.link(obj)
    return register(obj, name, mat)


# Single-primitive eye meshes with vertex colors preserve the runtime morph names.
eye_color_node = WHITE.node_tree.nodes.new("ShaderNodeVertexColor")
eye_color_node.layer_name = "EyeColor"
WHITE.node_tree.links.new(eye_color_node.outputs["Color"], principled_node(WHITE).inputs["Base Color"])
eye_glints = {}
eyes = []


def eye_surface_y(center, radii, x, z, proud):
    a, b, c = radii
    dx = (x - center[0]) / a
    dz = (z - center[2]) / c
    inside = max(0.0, 1.0 - dx * dx - dz * dz)
    return center[1] - b * math.sqrt(inside) - proud


def eye_highlight(name, center, radii, cx, cz, radius, lift, rings=4, cols=32):
    """White dot as a decal disc on the eyeball.

    A sphere intersecting the eye left a 25 degree shading crease around the
    highlight, and a domed disc left one at its skirt. A constant-lift decal has
    a perfectly smooth interior; only its boundary loop remains, and that loop
    faces forward and is never seen edge-on.
    """
    vertices = [(cx, eye_surface_y(center, radii, cx, cz, lift), cz)]
    for ring in range(1, rings + 1):
        fraction = ring / rings
        for col in range(cols):
            angle = math.tau * col / cols
            x = cx + radius * fraction * math.cos(angle)
            z = cz + radius * fraction * math.sin(angle)
            vertices.append((x, eye_surface_y(center, radii, x, z, lift), z))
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
    return register(obj, name, WHITE)


for side, suffix in [(1, "L"), (-1, "R")]:
    cx, cz = side * 0.33, 1.60
    radii = (0.104, 0.040, 0.104)
    cy = head_front_y(cx, cz, 0.022)
    center = (cx, cy, cz)
    eye = uv_sphere(f"Eye_{suffix}", center, radii, INK, EYE_SEGMENTS, EYE_RINGS)
    glint_a = eye_highlight("HighlightA", center, radii, cx - 0.027, cz + 0.032, 0.028, 0.0016)
    glint_b = eye_highlight("HighlightB", center, radii, cx + 0.023, cz - 0.025, 0.012, 0.0014)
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
    brows.append(face_band(f"Brow_{suffix}", [(side * x, z) for x, z in [(0.24, 2.105), (0.39, 2.10), (0.57, 1.98), (0.67, 1.79), (0.69, 1.67)]],
                           0.021, samples=64, sides=4, lift=0.0065, dome=0.0045))
    cheek_marks.append(face_patch(f"Blush_{suffix}", side * 0.63, 1.40, 0.19, 0.115, PINK))
    for index in range(4):
        x = side * 0.63 + (index - 1.5) * 0.068
        cheek_marks.append(face_band(f"Cheek_{suffix}_{index + 1}", [(x - 0.016, 1.365), (x + 0.016, 1.425)],
                                     0.011, samples=18, sides=3, lift=0.0225, dome=0.0025, taper=0.34))
tail = uv_sphere("Tail", (0, 0.38, 0.54), (0.13, 0.14, 0.13), YELLOW, TAIL_SEGMENTS, TAIL_RINGS)


MOUTH_SHAPES = {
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


# Mouth: solid ink decal matching the reference mark - three upward points (omega)
# over a rounded chin. v2.2 drew a single thin omega stroke, but the reference is a
# filled patch; at the desktop size the thin line read as a generic squiggle. The
# pale V inside the mark is a skin-coloured patch laid on top, not a hole, so the
# mouth keeps one ink material and a clean silhouette at any viewing angle.
MOUTH_CENTER_Z = 1.33
MOUTH_LIFT = 0.0042
MOUTH_INNER_LIFT = 0.0078
MOUTH_COLUMNS = 64
MOUTH_RINGS = 6

# Outer silhouette in local (x, z), radially traced off reference/front.jpg
# (1 bitmap px = 0.01 BU) and mirrored into a symmetric mark: two rounded corner
# nubs, a centre peak, two shallow notches, then a broad rounded chin with a
# small downward hook. The nubs merge into the body at z~0.05, which is what
# keeps the mark reading as one blob instead of three separate horns.
MOUTH_OUTLINE = [
    (0.084, 0.009), (0.106, 0.032), (0.124, 0.056), (0.128, 0.075),
    (0.112, 0.088), (0.092, 0.078), (0.070, 0.066), (0.055, 0.058),
    (0.040, 0.080), (0.022, 0.098), (0.000, 0.108), (-0.022, 0.098),
    (-0.040, 0.080), (-0.055, 0.058), (-0.070, 0.066), (-0.092, 0.078),
    (-0.112, 0.088), (-0.128, 0.075), (-0.124, 0.056), (-0.106, 0.032),
    (-0.084, 0.009), (-0.076, -0.006), (-0.074, -0.022), (-0.072, -0.038),
    (-0.067, -0.058), (-0.058, -0.078), (-0.043, -0.094), (-0.022, -0.105),
    (0.000, -0.111), (0.022, -0.105), (0.043, -0.094), (0.058, -0.078),
    (0.067, -0.058), (0.072, -0.038), (0.074, -0.022), (0.076, -0.006),
]

# Pale inner mark: small V/heart, notch on top, point at the bottom.
MOUTH_INNER_OUTLINE = [
    (-0.026, -0.010), (0.000, -0.032), (0.026, -0.010),
    (0.030, -0.045), (0.018, -0.062), (0.000, -0.078),
    (-0.018, -0.062), (-0.030, -0.045),
]


def mouth_outline(kind="neutral"):
    """Closed outline of one mouth shape, in absolute (x, z)."""
    if kind == "neutral":
        return [(x, MOUTH_CENTER_Z + z) for x, z in MOUTH_OUTLINE]
    width, height = MOUTH_SHAPES.get(kind, MOUTH_SHAPES["aa"])
    steps = 40
    points = []
    for index in range(steps):
        angle = math.tau * index / steps
        x = width * math.cos(angle)
        z = height * math.sin(angle)
        if kind == "happy":
            z += 0.035 * abs(x / width)
        elif kind == "sad":
            z -= 0.045 * abs(x / width)
        elif kind == "angry":
            z += 0.20 * x
        points.append((x, MOUTH_CENTER_Z + z))
    return points


def polar_rim(outline, columns):
    """Centre plus rim points sampled along uniform rays from that centre.

    Arc-length rim points are unevenly spaced in angle, so shrinking them toward
    the centroid folds the quads at a concave notch (the omega's two valleys
    reached 179 degrees of dihedral). Sampling the *angle* instead keeps every
    ring a true radial scale, which cannot cross itself on a star-shaped mark.
    """
    dense = hermite_path(outline, closed=True)
    cx = sum(point.x for point in dense) / len(dense)
    cz = sum(point.y for point in dense) / len(dense)
    edges = [(a, b) for a, b in zip(dense, dense[1:] + dense[:1]) if (b - a).length > 1e-9]
    rim = []
    for index in range(columns):
        angle = math.tau * index / columns
        direction = Vector((math.cos(angle), math.sin(angle)))
        farthest = 0.0
        for a, b in edges:
            edge = b - a
            denominator = direction.x * edge.y - direction.y * edge.x
            if abs(denominator) < 1e-12:
                continue
            offset = a - Vector((cx, cz))
            distance = (offset.x * edge.y - offset.y * edge.x) / denominator
            along = (offset.x * direction.y - offset.y * direction.x) / denominator
            if distance > 0.0 and -1e-9 <= along <= 1.0 + 1e-9:
                farthest = max(farthest, distance)
        rim.append(Vector((cx, cz)) + direction * farthest)
    return Vector((cx, cz)), rim


def filled_face_patch_vertices(outline, lift, rings=MOUTH_RINGS, columns=MOUTH_COLUMNS):
    """Solid decal: concentric radial rings from the outline centre, on the face."""
    center, rim = polar_rim(outline, columns)
    cx, cz = center.x, center.y
    vertices = [(cx, head_front_y(cx, cz, lift), cz)]
    for ring in range(1, rings + 1):
        t = ring / rings
        for point in rim:
            x = cx + (point.x - cx) * t
            z = cz + (point.y - cz) * t
            vertices.append((x, head_front_y(x, z, lift), z))
    return vertices


def filled_face_patch_faces(rings=MOUTH_RINGS, columns=MOUTH_COLUMNS):
    faces = [(0, 1 + col, 1 + (col + 1) % columns) for col in range(columns)]
    for ring in range(rings - 1):
        for col in range(columns):
            a = 1 + ring * columns + col
            b = 1 + ring * columns + (col + 1) % columns
            faces.append((a, a + columns, b + columns, b))
    return faces


def mouth_geometry(kind="neutral"):
    """Vertices for one mouth shape; every shape keeps the same vertex count."""
    return filled_face_patch_vertices(mouth_outline(kind), MOUTH_LIFT)


mouth_vertices = mouth_geometry("neutral")
mesh = bpy.data.meshes.new("Mouth_Mesh")
mesh.from_pydata(mouth_vertices, [], filled_face_patch_faces())
mesh.update()
mouth = bpy.data.objects.new("Mouth", mesh)
scene.collection.objects.link(mouth)
register(mouth, "Mouth", INK)

mouth_inner_vertices = filled_face_patch_vertices(
    [(x, MOUTH_CENTER_Z + z) for x, z in MOUTH_INNER_OUTLINE], MOUTH_INNER_LIFT)
inner_mesh = bpy.data.meshes.new("MouthInner_Mesh")
inner_mesh.from_pydata(mouth_inner_vertices, [], filled_face_patch_faces())
inner_mesh.update()
mouth_inner = bpy.data.objects.new("MouthInner", inner_mesh)
scene.collection.objects.link(mouth_inner)
register(mouth_inner, "MouthInner", YELLOW)

# Save M1 editable blockout with all primitives still separate.
bpy.ops.wm.save_as_mainfile(filepath=str(SOURCE / "usagi_blockout.blend"))

# Fuse body/head/limbs for a clean continuous silhouette, then smooth normals.
select_only(body_parts)
bpy.ops.object.join()
body = bpy.context.object
body.name = "UsagiBody"
created = [body] + ears + eyes + brows + cheek_marks + [mouth, mouth_inner, tail]
remesh = body.modifiers.new("Continuous rounded body", "REMESH")
remesh.mode = "VOXEL"
remesh.voxel_size = BODY_VOXEL_SIZE
remesh.adaptivity = 0.0
remesh.use_smooth_shade = True
bpy.ops.object.modifier_apply(modifier=remesh.name)
smooth = body.modifiers.new("Surface relaxation", "SMOOTH")
smooth.factor = BODY_SMOOTH_FACTOR
smooth.iterations = BODY_SMOOTH_ITERATIONS
bpy.ops.object.modifier_apply(modifier=smooth.name)
shade_smooth(body)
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
    add_bone(f"Ear_{suffix}_Base", (side * EAR_CENTER_X, 0, 2.24), (side * (EAR_CENTER_X + 0.005), 0, 2.56), "Head")
    add_bone(f"Ear_{suffix}_Mid", (side * (EAR_CENTER_X + 0.005), 0, 2.56), (side * (EAR_CENTER_X + 0.010), 0, 2.88), f"Ear_{suffix}_Base")
    add_bone(f"Ear_{suffix}_Tip", (side * (EAR_CENTER_X + 0.010), 0, 2.88), (side * (EAR_CENTER_X + 0.015), 0, 3.20), f"Ear_{suffix}_Mid")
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
            t = (z - EAR_BASE_Z) / EAR_LENGTH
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
for face_part in [*eyes, *brows, *cheek_marks, mouth, mouth_inner, tail]:
    apply_weights(face_part)

armature["character"] = "Usagi / 涔岃惃濂?(personal fan art)"
armature["asset_version"] = "2.3.0"
armature["coordinate_note"] = "Blender Z-up, front=-Y; glTF Y-up, front=+Z; height 3.20 design units"
armature["runtime_ear_bones"] = "Ear_L_Base,Ear_L_Mid,Ear_L_Tip,Ear_R_Base,Ear_R_Mid,Ear_R_Tip"

# M3 export only the character, never the preview lights and camera.
# Shape key values must be zero, otherwise Blender writes them into
# mesh.weights and three.js starts with every morph fully applied.
for part in [*eyes, mouth]:
    if part.data.shape_keys:
        for key in part.data.shape_keys.key_blocks:
            key.value = 0.0
export_objects = [armature, body, *ears, *eyes, *brows, *cheek_marks, mouth, mouth_inner, tail]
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
studio_background = world_background(world)
studio_background.inputs["Color"].default_value = (0.72, 0.78, 0.90, 1)
studio_background.inputs["Strength"].default_value = 0.5
add_area("KeySoftbox", (-3.5, -4.5, 6), 500, 4.0)
add_area("FillSoftbox", (4.0, -2.5, 3.5), 300, 3.5)
add_area("EarRim", (0.5, 3.0, 5.0), 450, 3.0)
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


if not SKIP_RENDERS:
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
    "version": "2.3.0",
    "blenderVersion": bpy.app.version_string,
    "surfaceQuality": {
        "bodyVoxelSize": BODY_VOXEL_SIZE,
        "bodySmooth": {"factor": BODY_SMOOTH_FACTOR, "iterations": BODY_SMOOTH_ITERATIONS},
        "bodyLoft": [BODY_LOFT_ROWS, BODY_LOFT_COLS],
        "earLoft": [EAR_ROWS, EAR_COLS],
        "eyeSphere": [EYE_SEGMENTS, EYE_RINGS],
        "tailSphere": [TAIL_SEGMENTS, TAIL_RINGS],
        "mouthPatch": {"columns": MOUTH_COLUMNS, "rings": MOUTH_RINGS,
                       "lift": MOUTH_LIFT, "innerLift": MOUTH_INNER_LIFT,
                       "outerExtent": [0.260, 0.218]},
        "silhouetteSpline": "natural cubic (C2)",
        "earCaps": "rounded pole caps",
        "innerEar": "conforming patch, no solidify rim",
        "eyeHighlight": "conforming disc",
        "faceInk": "flat conforming band, no bevel tube",
    },
    "objects": [{"name": obj.name, "type": obj.type, "vertices": len(obj.data.vertices) if obj.type == "MESH" else None, "polygons": len(obj.data.polygons) if obj.type == "MESH" else None} for obj in export_objects],
    "totalMeshVertices": sum(len(obj.data.vertices) for obj in export_objects if obj.type == "MESH"),
    "totalMeshPolygons": sum(len(obj.data.polygons) for obj in export_objects if obj.type == "MESH"),
    "bones": bones,
    "morphTargets": morph_targets,
    "materials": [YELLOW.name, PINK.name, INK.name, WHITE.name],
    "visualReference": "reference/user-reference.png (user supplied, local comparison only)",
    "palette": {"body": "#FFF0C3", "pink": "#F5B7C7", "ink": "#191713"},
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
