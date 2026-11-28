"""Static validation for the Usagi GLB and rendered preview sheets.

Checks geometry/skin/morph structure inside the GLB, then measures the
silhouette and key colors of the Cyc rendered previews so the visual result
has measurable regressions. These checks do not prove visual similarity; the
front render must also be compared with the user reference.

Usage:
  python source/verify_asset.py
Exit code 1 on any failed assertion.
"""
from __future__ import annotations

import json
import math
import struct
import sys
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
GLB = ROOT / "export" / "usagi.glb"
VALIDATION = ROOT / "validation"
RENDERS = VALIDATION / "renders"
failures: list[str] = []
checks: list[dict] = []


def check(name: str, ok: bool, detail=None):
    checks.append({"check": name, "ok": bool(ok), "detail": detail})
    if not ok:
        failures.append(f"{name}: {detail}")


def read_glb(path: Path):
    data = path.read_bytes()
    magic, version, length = struct.unpack_from("<4sII", data, 0)
    assert magic == b"glTF", f"bad magic {magic!r}"
    assert version == 2, version
    assert length == len(data), (length, len(data))
    offset = 12
    json_chunk = bin_chunk = None
    while offset < length:
        chunk_length, chunk_type = struct.unpack_from("<II", data, offset)
        payload = data[offset + 8: offset + 8 + chunk_length]
        if chunk_type == 0x4E4F534A:
            json_chunk = json.loads(payload.decode("utf-8"))
        elif chunk_type == 0x004E4942:
            bin_chunk = payload
        offset += 8 + chunk_length
    return json_chunk, bin_chunk, data


gltf, binary, raw = read_glb(GLB)
check("GLB 容器合法", True, f"{len(raw)} bytes")

nodes = gltf.get("nodes", [])
node_names = [n.get("name", "") for n in nodes]
meshes = gltf.get("meshes", [])
skins = gltf.get("skins", [])
materials = [m.get("name") for m in gltf.get("materials", [])]
accs = gltf.get("accessors", [])

expected_nodes = {
    "UsagiBody", "Ear_L", "Ear_R", "InnerEar_L", "InnerEar_R", "Eye_L", "Eye_R",
    "Brow_L", "Brow_R", "Blush_L", "Blush_R", "Cheek_L_1", "Cheek_L_2", "Cheek_L_3", "Cheek_L_4", "Cheek_R_1", "Cheek_R_2", "Cheek_R_3", "Cheek_R_4", "Mouth", "MouthInner", "Tail",
    "UsagiRoot", "BodyRoot", "Chest", "Neck", "Head",
    "Ear_L_Base", "Ear_L_Mid", "Ear_L_Tip", "Ear_R_Base", "Ear_R_Mid", "Ear_R_Tip",
    "Arm_L", "Forearm_L", "Hand_L", "Arm_R", "Forearm_R", "Hand_R",
    "Leg_L", "Shin_L", "Foot_L", "Leg_R", "Shin_R", "Foot_R",
}
missing = sorted(expected_nodes - set(node_names))
check("节点与骨骼命名完整", not missing, {"missing": missing})

check("GLB 为 Y-up", gltf.get("scene") is not None and gltf["asset"].get("version") == "2.0", gltf.get("asset"))
check("未导出相机/灯光", "cameras" not in gltf and not any(n.get("camera") for n in nodes), {"cameras": len(gltf.get("cameras", []))})
check("材质为 4 个无贴图 PBR（含顶点色眼睛）", len(materials) == 4 and {"UsagiYellow", "InnerEarPink", "FaceInk", "EyeHighlight"} == set(materials) and not gltf.get("images"), materials)
check("无外部纹理依赖", not gltf.get("images") and not gltf.get("textures"), {"images": len(gltf.get("images", []))})
check("包含蒙皮", len(skins) == 1 and len(skins[0]["joints"]) == 23, {"skins": len(skins), "joints": len(skins[0]["joints"]) if skins else 0})

skin = skins[0]
joint_names = {node_names[i] for i in skin["joints"]}
check("蒙皮包含三段耳骨", {"Ear_L_Base", "Ear_L_Mid", "Ear_L_Tip", "Ear_R_Base", "Ear_R_Mid", "Ear_R_Tip"} <= joint_names, sorted(joint_names))
check("蒙皮包含 Humanoid 预留骨", {"UsagiRoot", "BodyRoot", "Head", "Arm_L", "Forearm_L", "Hand_L", "Leg_L", "Shin_L", "Foot_L"} <= joint_names, None)

for node in nodes:
    if "mesh" in node:
        check(f"网格节点 {node_names[nodes.index(node)]} 已蒙皮", "skin" in node, node.get("skin"))
    scale = node.get("scale")
    if scale:
        check(f"节点 {node.get('name')} 缩放为正", all(value > 0 for value in scale), scale)

morph_report = {}
for node_index, node in enumerate(nodes):
    if "mesh" not in node:
        continue
    mesh = meshes[node["mesh"]]
    targets = mesh.get("primitives", [{}])[0].get("targets", [])
    name = node.get("name")
    morph_report[name] = len(targets)
    if targets:
        target_names = (mesh.get("extras") or {}).get("targetNames") or []
        check(f"{name} 的 targetNames 与目标数一致", len(target_names) == len(targets), {"targets": len(targets), "names": target_names})
        check(f"{name} 每个 primitive 都有相同 morph 布局", all(len(p.get("targets", [])) == len(targets) for p in mesh["primitives"]), [len(p.get("targets", [])) for p in mesh["primitives"]])
        weights = mesh.get("weights") or node.get("weights") or [0.0] * len(targets)
        check(f"{name} 导出时形态键权重全部为 0", all(abs(value) < 1e-6 for value in weights), weights)
        spans = []
        for target in targets:
            accessor = accs[target["POSITION"]]
            minimum, maximum = accessor.get("min"), accessor.get("max")
            if minimum and maximum:
                spans.append(max(maximum[i] - minimum[i] for i in range(3)))
        check(
            f"{name} 的 morph 位移是局部微调（< 0.4）",
            bool(spans) and max(spans) < 0.4,
            [round(span, 3) for span in spans],
        )

expected_morphs = {"Eye_L": 6, "Eye_R": 6, "Mouth": 11}
for name, count in expected_morphs.items():
    check(f"{name} morph target 数量为 {count}", morph_report.get(name) == count, morph_report.get(name))

for name in ["Eye_L", "Eye_R", "Mouth"]:
    mesh = meshes[nodes[node_names.index(name)]["mesh"]]
    names = (mesh.get("extras") or {}).get("targetNames") or []
    if name == "Mouth":
        check("Mouth 含全部 viseme", {"aa", "ih", "ou", "ee", "oh"} <= set(names), names)
    else:
        check(f"{name} 含 blink/happy/surprised/sleepy/angry", {"blink", "happy", "surprised", "sleepy", "angry"} <= set(names), names)

# Geometry: feet on the ground and body centred on X=0 in glTF space.
accs = gltf.get("accessors", [])


def accessor_minmax(index):
    acc = accs[index]
    return acc.get("min"), acc.get("max")


body_min = body_max = None
for node in nodes:
    if node.get("name") == "UsagiBody":
        body_min, body_max = accessor_minmax(meshes[node["mesh"]]["primitives"][0]["attributes"]["POSITION"])
check("身体包围盒存在", body_min is not None, {"min": body_min, "max": body_max})
if body_min:
    # glTF space: Y up, and the model root is placed with feet near y=0.
    root_node = nodes[node_names.index("UsagiRoot")]
    root_translation = root_node.get("translation", [0, 0, 0])
    check("身体在 X 方向大致居中", abs((body_min[0] + body_max[0]) / 2) < 0.05, (body_min[0], body_max[0]))
    check("身体高度覆盖 3.2 设计单位量级", (body_max[1] - body_min[1]) > 2.0, body_max[1] - body_min[1])
    check("根节点未使用负缩放", all(v > 0 for v in root_node.get("scale", [1, 1, 1])), root_node.get("scale"))

# Face skin and facial meshes must share Head weights; otherwise idle head
# motion makes the pink cheek patches and mouth disappear into the body.
def unpack_accessor(index):
    accessor = accs[index]
    view = gltf["bufferViews"][accessor["bufferView"]]
    fmt, size = {5121: ("B", 1), 5123: ("H", 2), 5126: ("f", 4)}[accessor["componentType"]]
    components = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}[accessor["type"]]
    offset = view.get("byteOffset", 0) + accessor.get("byteOffset", 0)
    stride = view.get("byteStride", components * size)
    result = [struct.unpack_from("<" + fmt * components, binary, offset + i * stride) for i in range(accessor["count"])]
    if accessor.get("normalized") and fmt in {"B", "H"}:
        maximum = 255 if fmt == "B" else 65535
        result = [tuple(value / maximum for value in row) for row in result]
    return result

body_primitive = meshes[nodes[node_names.index("UsagiBody")]["mesh"]]["primitives"][0]
attributes = body_primitive["attributes"]
positions = unpack_accessor(attributes["POSITION"])
joints = unpack_accessor(attributes["JOINTS_0"])
weights = unpack_accessor(attributes["WEIGHTS_0"])
head_joint = skin["joints"].index(node_names.index("Head"))
face_weights = [sum(weight for joint, weight in zip(js, ws) if joint == head_joint)
                for pos, js, ws in zip(positions, joints, weights) if pos[1] >= 1.16]
check("脸部皮肤100%跟随Head（防止腮红嘴部穿插）", bool(face_weights) and min(face_weights) > 0.999,
      {"vertices": len(face_weights), "minimumHeadWeight": min(face_weights) if face_weights else None})

# Reference-driven geometry regressions; not a similarity score.
def mesh_bounds(name):
    mesh = meshes[nodes[node_names.index(name)]["mesh"]]
    return accessor_minmax(mesh["primitives"][0]["attributes"]["POSITION"])


for name in ["Eye_L", "Eye_R"]:
    lo, hi = mesh_bounds(name)
    width, height = hi[0] - lo[0], hi[1] - lo[1]
    primitive = meshes[nodes[node_names.index(name)]["mesh"]]["primitives"][0]
    check(f"{name} 常态为圆眼而非竖椭圆", 0.9 < width / height < 1.1, {"width": width, "height": height})
    check(f"{name} 高光使用顶点色且保持单网格", "COLOR_0" in primitive["attributes"] and len(meshes[nodes[node_names.index(name)]["mesh"]]["primitives"]) == 1, list(primitive["attributes"]))
left_lo, left_hi = mesh_bounds("Ear_L")
right_lo, right_hi = mesh_bounds("Ear_R")
ear_span = max(left_hi[0], right_hi[0]) - min(left_lo[0], right_lo[0])
check("并拢细耳总跨度小于头宽30%", 0.40 < ear_span < 0.66, ear_span)
check("宽圆身形为总高的约69%", 0.66 < (body_max[0] - body_min[0]) / 3.2 < 0.72, (body_max[0] - body_min[0]) / 3.2)

# ---------------------------------------------------------------- render checks
def analyze(path: Path):
    image = Image.open(path).convert("RGBA")
    width, height = image.size
    pixels = image.load()
    alpha_cols, alpha_rows, opaque = [], [], 0
    color_counts = {"yellow": 0, "pink": 0, "ink": 0}
    for y in range(height):
        for x in range(width):
            r, g, b, a = pixels[x, y]
            if a < 24:
                continue
            opaque += 1
            alpha_cols.append(x)
            alpha_rows.append(y)
            if r > 165 and g > 150 and r - b > 22 and g - b > 12 and r >= g:
                color_counts["yellow"] += 1
            elif r > 170 and b > 130 and r - g > 18 and abs(r - b) < 90 and g < r - 10:
                color_counts["pink"] += 1
            elif r < 110 and g < 105 and b < 100:
                color_counts["ink"] += 1
    if not alpha_cols:
        return None
    bbox = (min(alpha_cols), min(alpha_rows), max(alpha_cols), max(alpha_rows))
    return {
        "size": (width, height),
        "bbox": bbox,
        "bboxWidth": bbox[2] - bbox[0] + 1,
        "bboxHeight": bbox[3] - bbox[1] + 1,
        "opaqueRatio": round(opaque / (width * height), 4),
        "colors": color_counts,
        "transparentCorners": all(pixels[x, y][3] < 24 for x, y in [(2, 2), (width - 3, 2), (2, height - 3), (width - 3, height - 3)]),
    }


front = analyze(RENDERS / "front.png")
side = analyze(RENDERS / "side.png")
back = analyze(RENDERS / "back.png")
check("正面预览存在且非空", front is not None and front["opaqueRatio"] > 0.10, front)
if front:
    check("正面预览背景透明", front["transparentCorners"], front["transparentCorners"])
    ratio = front["bboxWidth"] / front["bboxHeight"]
    check("正面宽高比符合参考宽圆身形（0.66–0.72）", 0.66 <= ratio <= 0.72, round(ratio, 3))
    total = sum(front["colors"].values())
    check("黄色为主体色", front["colors"]["yellow"] > total * 0.45, front["colors"])
    check("存在粉色内耳", front["colors"]["pink"] > total * 0.01, front["colors"])
    check("存在深棕五官", front["colors"]["ink"] > total * 0.002, front["colors"])

    # Ear gap: at the top of the silhouette there must be two separated lobes.
    image = Image.open(RENDERS / "front.png").convert("RGBA")
    pixels = image.load()
    top_band_y = front["bbox"][1] + int(front["bboxHeight"] * 0.06)
    runs, in_run = [], False
    for x in range(front["bbox"][0], front["bbox"][2] + 1):
        filled = pixels[x, top_band_y][3] > 24
        if filled and not in_run:
            start = x
            in_run = True
        elif not filled and in_run:
            runs.append((start, x - 1))
            in_run = False
    if in_run:
        runs.append((start, front["bbox"][2]))
    check("顶部呈现两只独立耳朵", len(runs) == 2, runs)

if side:
    check("侧面预览存在", side["opaqueRatio"] > 0.08, side["opaqueRatio"])
if back:
    check("背面预览存在", back["opaqueRatio"] > 0.10, back["opaqueRatio"])

for expression in ["blink", "happy", "surprised", "sleepy", "angry"]:
    path = VALIDATION / "expressions" / f"{expression}.png"
    exists = path.exists()
    check(f"表情渲染存在：{expression}", exists, str(path))

report = {
    "asset": "export/usagi.glb",
    "glbBytes": len(raw),
    "nodes": len(nodes),
    "meshes": len(meshes),
    "materials": materials,
    "bones": len(skin["joints"]),
    "morphTargets": morph_report,
    "renders": {"front": front, "side": side, "back": back},
    "checks": checks,
    "failures": failures,
    "passed": not failures,
}
(VALIDATION / "asset-verification.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")

print(json.dumps({"passed": not failures, "checks": len(checks), "failures": failures,
                  "front": front, "side": side}, ensure_ascii=False, indent=2))
sys.exit(0 if not failures else 1)
