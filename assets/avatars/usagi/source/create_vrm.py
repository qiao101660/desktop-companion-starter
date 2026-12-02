"""Post-process export/usagi.glb into a VRM 1.0 file without touching geometry.

Only the JSON chunk is rewritten: node/joint/morph indices and the binary
buffer stay byte-identical, so the GLB and VRM cannot drift apart.

Usage:
  python source/create_vrm.py
"""
from __future__ import annotations

import json
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
GLB = ROOT / "export" / "usagi.glb"
VRM = ROOT / "export" / "usagi.vrm"
REPORT = ROOT / "validation" / "vrm-asset.json"

LICENSE_URL = "https://vrm.dev/licenses/1.0/"

HUMANOID_MAP = {
    "hips": "UsagiRoot",
    "spine": "BodyRoot",
    "chest": "Chest",
    "neck": "Neck",
    "head": "Head",
    "leftUpperArm": "Arm_L",
    "leftLowerArm": "Forearm_L",
    "leftHand": "Hand_L",
    "rightUpperArm": "Arm_R",
    "rightLowerArm": "Forearm_R",
    "rightHand": "Hand_R",
    "leftUpperLeg": "Leg_L",
    "leftLowerLeg": "Shin_L",
    "leftFoot": "Foot_L",
    "rightUpperLeg": "Leg_R",
    "rightLowerLeg": "Shin_R",
    "rightFoot": "Foot_R",
}

# Morph targets that each expression should drive, per mesh name.
EXPRESSIONS = {
    "preset": {
        "blink": {"Eye_L": "blink", "Eye_R": "blink"},
        "happy": {"Eye_L": "happy", "Eye_R": "happy", "Mouth": "happy"},
        "surprised": {"Eye_L": "surprised", "Eye_R": "surprised", "Mouth": "surprised"},
        "angry": {"Eye_L": "angry", "Eye_R": "angry", "Mouth": "angry"},
        "aa": {"Mouth": "aa"},
        "ih": {"Mouth": "ih"},
        "ou": {"Mouth": "ou"},
        "ee": {"Mouth": "ee"},
        "oh": {"Mouth": "oh"},
    },
    "custom": {
        "sleepy": {"Eye_L": "sleepy", "Eye_R": "sleepy", "Mouth": "sleepy"},
        "sad": {"Mouth": "sad"},
        "excited": {"Eye_L": "excited", "Eye_R": "excited", "Mouth": "excited"},
    },
}

SPRINGS = [
    {"name": "ear.L", "joints": ["Ear_L_Base", "Ear_L_Mid", "Ear_L_Tip"]},
    {"name": "ear.R", "joints": ["Ear_R_Base", "Ear_R_Mid", "Ear_R_Tip"]},
]


def read_glb(path: Path):
    data = path.read_bytes()
    magic, version, total = struct.unpack_from("<4sII", data, 0)
    if magic != b"glTF" or version != 2 or total != len(data):
        raise ValueError("not a valid binary glTF 2.0 container")
    offset, json_chunk, bin_chunk = 12, None, None
    while offset < total:
        chunk_length, chunk_type = struct.unpack_from("<II", data, offset)
        payload = data[offset + 8: offset + 8 + chunk_length]
        if chunk_type == 0x4E4F534A:
            json_chunk = json.loads(payload.decode("utf-8"))
        elif chunk_type == 0x004E4942:
            bin_chunk = payload
        offset += 8 + chunk_length
    return json_chunk, bin_chunk


def write_glb(path: Path, gltf: dict, binary: bytes):
    payload = json.dumps(gltf, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    payload += b" " * ((4 - len(payload) % 4) % 4)
    chunks = [(0x4E4F534A, payload)]
    if binary is not None:
        padding = (4 - len(binary) % 4) % 4
        chunks.append((0x004E4942, binary + b"\x00" * padding))
    total = 12 + sum(8 + len(chunk) for _, chunk in chunks)
    out = struct.pack("<4sII", b"glTF", 2, total)
    for chunk_type, chunk in chunks:
        out += struct.pack("<II", len(chunk), chunk_type) + chunk
    path.write_bytes(out)


def fail(message: str):
    print(f"VRM_BUILD_FAILED: {message}", file=sys.stderr)
    sys.exit(1)


gltf, binary = read_glb(GLB)
nodes = gltf.get("nodes", [])
names = [node.get("name", "") for node in nodes]
index_by_name = {}
for i, name in enumerate(names):
    if name in index_by_name:
        fail(f"出现重复节点名 {name}")
    index_by_name[name] = i

# ---------------------------------------------------------------- humanoid
human_bones = {}
for humanoid_name, node_name in HUMANOID_MAP.items():
    if node_name not in index_by_name:
        fail(f"缺少 humanoid 节点 {node_name}（{humanoid_name}）")
    human_bones[humanoid_name] = {"node": index_by_name[node_name]}

for humanoid_name, node_name in HUMANOID_MAP.items():
    node = nodes[index_by_name[node_name]]
    scale = node.get("scale", [1, 1, 1])
    if any(value <= 0 for value in scale) or (max(scale) - min(scale)) > 1e-4:
        fail(f"{node_name} 的缩放不是正的等比缩放：{scale}")


def parent_index(index: int):
    for candidate_index, node in enumerate(nodes):
        if index in node.get("children", []):
            return candidate_index
    return None


def is_ancestor(ancestor: int, node: int) -> bool:
    cursor = parent_index(node)
    while cursor is not None:
        if cursor == ancestor:
            return True
        cursor = parent_index(cursor)
    return False


REQUIRED_CHAINS = [
    ("hips", "spine"), ("spine", "chest"), ("chest", "neck"), ("neck", "head"),
    ("chest", "leftUpperArm"), ("leftUpperArm", "leftLowerArm"), ("leftLowerArm", "leftHand"),
    ("chest", "rightUpperArm"), ("rightUpperArm", "rightLowerArm"), ("rightLowerArm", "rightHand"),
    ("hips", "leftUpperLeg"), ("leftUpperLeg", "leftLowerLeg"), ("leftLowerLeg", "leftFoot"),
    ("hips", "rightUpperLeg"), ("rightUpperLeg", "rightLowerLeg"), ("rightLowerLeg", "rightFoot"),
]
for parent, child in REQUIRED_CHAINS:
    if not is_ancestor(human_bones[parent]["node"], human_bones[child]["node"]):
        fail(f"humanoid 层级错误：{parent} 不是 {child} 的祖先")

# -------------------------------------------------------------- expressions
meshes = gltf.get("meshes", [])
mesh_node_index = {}
for index, node in enumerate(nodes):
    if "mesh" in node:
        mesh_node_index[node.get("name")] = index


def morph_binds(mapping):
    binds = []
    for mesh_name, target_name in mapping.items():
        node_index = mesh_node_index.get(mesh_name)
        if node_index is None:
            fail(f"找不到带网格的节点 {mesh_name}")
        mesh = meshes[nodes[node_index]["mesh"]]
        target_names = (mesh.get("extras") or {}).get("targetNames") or []
        if target_names.count(target_name) != 1:
            fail(f"{mesh_name} 缺少唯一 morph target {target_name}：{target_names}")
        target_index = target_names.index(target_name)
        for primitive in mesh["primitives"]:
            if len(primitive.get("targets", [])) != len(target_names):
                fail(f"{mesh_name} 的 primitive morph 布局不一致")
        binds.append({"node": node_index, "index": target_index, "weight": 1.0})
    return binds


expressions = {"preset": {}, "custom": {}}
for group, entries in EXPRESSIONS.items():
    for name, mapping in entries.items():
        expressions[group][name] = {"morphTargetBinds": morph_binds(mapping)}

# -------------------------------------------------------------- spring bones
springs = []
for spring in SPRINGS:
    joint_nodes = []
    for joint_name in spring["joints"]:
        if joint_name not in index_by_name:
            fail(f"缺少弹簧骨骼节点 {joint_name}")
        joint_nodes.append(index_by_name[joint_name])
    for parent, child in zip(joint_nodes, joint_nodes[1:]):
        if parent_index(child) != parent:
            fail(f"{spring['name']} 的关节不是直接父子关系")
    joints = []
    for position, node_index in enumerate(joint_nodes):
        if position == len(joint_nodes) - 1:
            joints.append({"node": node_index})
            continue
        joints.append({
            "node": node_index,
            "hitRadius": 0.035,
            "stiffness": 2.2,
            "gravityPower": 0.02,
            "gravityDir": [0.0, -1.0, 0.0],
            "dragForce": 0.55,
        })
    springs.append({"name": spring["name"], "joints": joints})

# --------------------------------------------------------------------- write
extensions = gltf.setdefault("extensions", {})
extensions["VRMC_vrm"] = {
    "specVersion": "1.0",
    "meta": {
        "name": "Usagi Desktop Companion (fan art)",
        "version": "2.0.0",
        "authors": ["Personal fan-art prototype"],
        "copyrightInformation": "非官方个人同人原型，角色权利归原权利人，默认不授权再分发或商用。",
        "licenseUrl": LICENSE_URL,
        "avatarPermission": "onlyAuthor",
        "allowExcessivelyViolentUsage": False,
        "allowExcessivelySexualUsage": False,
        "commercialUsage": "personalNonProfit",
        "allowRedistribution": False,
        "modification": "prohibited",
        "creditNotation": "required",
    },
    "humanoid": {"humanBones": human_bones},
    "expressions": expressions,
}
extensions["VRMC_springBone"] = {"specVersion": "1.0", "springs": springs}

used = gltf.setdefault("extensionsUsed", [])
for extension in ["VRMC_vrm", "VRMC_springBone"]:
    if extension not in used:
        used.append(extension)

write_glb(VRM, gltf, binary)

report = {
    "asset": "export/usagi.vrm",
    "specVersion": "1.0",
    "bytes": VRM.stat().st_size,
    "licenseUrl": LICENSE_URL,
    "humanoid": {name: node for name, node in ((k, v["node"]) for k, v in human_bones.items())},
    "humanoidCount": len(human_bones),
    "expressions": {group: sorted(entries) for group, entries in expressions.items()},
    "expressionBinds": {
        group: {name: value["morphTargetBinds"] for name, value in entries.items()}
        for group, entries in expressions.items()
    },
    "springs": [{"name": s["name"], "joints": [j["node"] for j in s["joints"]]} for s in springs],
    "cameras": len(gltf.get("cameras", [])),
    "extensionsUsed": gltf["extensionsUsed"],
}
REPORT.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
print(json.dumps({"ok": True, "path": str(VRM), "bytes": report["bytes"],
                  "expressions": report["expressions"], "springs": len(springs)}, ensure_ascii=False))
