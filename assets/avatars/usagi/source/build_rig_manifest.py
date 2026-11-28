"""Build `rig-manifest.json` from the shipped GLB: the real bone hierarchy, skin
bindings, weight coverage, morph targets, animation clips and the semantic name
mapping that the runtime controllers must use.

V0.2 / Day 1 requires the *actual* asset names, not the design names, so this reads
the GLB that the desktop app loads instead of the .blend.

Usage:
  python source/build_rig_manifest.py [path/to/usagi.glb]
Exit code 1 when a structural expectation fails (the manifest is still written).
"""
from __future__ import annotations

import hashlib
import json
import math
import re
import struct
import sys
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[1]
GLB_DEFAULT = ROOT / "export" / "usagi.glb"
OUT = ROOT / "rig-manifest.json"

COMPONENT = {5120: ("b", 1), 5121: ("B", 1), 5122: ("h", 2), 5123: ("H", 2), 5125: ("I", 4), 5126: ("f", 4)}
WIDTH = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}

# Design names required by the V0.2 controller → resolved against the real asset.
SEMANTIC = {
    "bodyRoot": ["BodyRoot", "UsagiBody"],
    "head": ["Head", "Neck"],
    "earLeft.base": ["Ear_L_Base"],
    "earLeft.mid": ["Ear_L_Mid"],
    "earLeft.tip": ["Ear_L_Tip"],
    "earRight.base": ["Ear_R_Base"],
    "earRight.mid": ["Ear_R_Mid"],
    "earRight.tip": ["Ear_R_Tip"],
    "armLeft": ["Arm_L"],
    "armRight": ["Arm_R"],
    "legLeft": ["Leg_L", "Shin_L", "Foot_L"],
    "legRight": ["Leg_R", "Shin_R", "Foot_R"],
    "root": ["UsagiRoot"],
}


def read_glb(path: Path):
    data = path.read_bytes()
    magic, version, length = struct.unpack_from("<4sII", data, 0)
    assert magic == b"glTF", magic
    assert version == 2, version
    assert length == len(data), (length, len(data))
    offset, gltf, binary = 12, None, None
    while offset < length:
        chunk_length, chunk_type = struct.unpack_from("<II", data, offset)
        payload = data[offset + 8: offset + 8 + chunk_length]
        if chunk_type == 0x4E4F534A:
            gltf = json.loads(payload.decode("utf-8"))
        elif chunk_type == 0x004E4942:
            binary = payload
        offset += 8 + chunk_length
    return gltf, binary, data


def make_reader(gltf, binary):
    accs, views = gltf["accessors"], gltf["bufferViews"]

    def read(index):
        acc = accs[index]
        view = views[acc["bufferView"]]
        fmt, size = COMPONENT[acc["componentType"]]
        count, ncomp = acc["count"], WIDTH[acc["type"]]
        base = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
        stride = view.get("byteStride") or (ncomp * size)
        dtype = np.dtype(f"<{fmt}")
        if stride == ncomp * size:
            return np.frombuffer(binary, dtype=dtype, count=count * ncomp, offset=base).reshape(count, ncomp)
        out = np.empty((count, ncomp), dtype=np.dtype(f"<{fmt}"))
        for i in range(count):
            out[i] = np.frombuffer(binary, dtype=dtype, count=ncomp, offset=base + i * stride)
        return out

    return read


def main() -> int:
    glb = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else GLB_DEFAULT
    gltf, binary, raw = read_glb(glb)
    read = make_reader(gltf, binary)
    nodes = gltf["nodes"]
    names = [node.get("name", f"node_{index}") for index, node in enumerate(nodes)]
    parents = {}
    for index, node in enumerate(nodes):
        for child in node.get("children", []):
            parents[child] = index

    skin = gltf["skins"][0]
    joint_indices = list(skin["joints"])
    joint_names = [names[index] for index in joint_indices]

    def rest_trs(index):
        node = nodes[index]
        return {
            "translation": [round(v, 6) for v in node.get("translation", [0, 0, 0])],
            "rotation": [round(v, 6) for v in node.get("rotation", [0, 0, 0, 1])],
            "scale": [round(v, 6) for v in node.get("scale", [1, 1, 1])],
        }

    bones = []
    for order, index in enumerate(joint_indices):
        parent = parents.get(index)
        bones.append({
            "order": order,
            "name": names[index],
            "nodeIndex": index,
            "parent": names[parent] if parent is not None else None,
            "children": [names[child] for child in nodes[index].get("children", [])],
            "rest": rest_trs(index),
            "hasInverseBindMatrix": "inverseBindMatrices" in skin,
        })

    meshes = []
    checks = []

    def check(name, ok, detail=None):
        checks.append({"check": name, "ok": bool(ok), "detail": detail})

    for node_index, node in enumerate(nodes):
        if "mesh" not in node:
            continue
        mesh = gltf["meshes"][node["mesh"]]
        primitives = mesh["primitives"]
        primitive = primitives[0]
        attributes = primitive["attributes"]
        skinned = "skin" in node
        entry = {
            "name": names[node_index],
            "nodeIndex": node_index,
            "skinned": skinned,
            "mesh": mesh.get("name", f"mesh_{node['mesh']}"),
            "primitives": len(primitives),
            "vertices": int(gltf["accessors"][attributes["POSITION"]]["count"]),
            "triangles": int(gltf["accessors"][primitive["indices"]]["count"] // 3) if "indices" in primitive else None,
            "hasSkinIndex": "JOINTS_0" in attributes,
            "hasSkinWeight": "WEIGHTS_0" in attributes,
            "materials": [gltf["materials"][p["material"]].get("name") if "material" in p else None for p in primitives],
            "morphTargets": (mesh.get("extras") or {}).get("targetNames", []),
        }
        if skinned:
            entry["skinJoints"] = joint_names
            weights = read(attributes["WEIGHTS_0"]).astype(np.float64)
            sums = weights.sum(axis=1)
            joints = read(attributes["JOINTS_0"]).astype(np.int64)
            used = {}
            for row in range(weights.shape[0]):
                for slot in range(weights.shape[1]):
                    weight = float(weights[row, slot])
                    if weight <= 1e-5:
                        continue
                    name = joint_names[int(joints[row, slot])]
                    entry_used = used.setdefault(name, {"vertices": 0, "weightSum": 0.0, "maxWeight": 0.0})
                    entry_used["vertices"] += 1
                    entry_used["weightSum"] += weight
                    entry_used["maxWeight"] = max(entry_used["maxWeight"], weight)
            entry["weightSum"] = {
                "min": round(float(sums.min()), 6),
                "max": round(float(sums.max()), 6),
                "mean": round(float(sums.mean()), 6),
            }
            entry["unweightedVertices"] = int((sums < 1e-5).sum())
            entry["jointsUsed"] = {
                key: {"vertices": value["vertices"], "weightSum": round(value["weightSum"], 3),
                      "maxWeight": round(value["maxWeight"], 3)}
                for key, value in sorted(used.items())
            }
            check(f"蒙皮网格 {entry['name']} 有权重", entry["hasSkinIndex"] and entry["hasSkinWeight"], None)
            check(f"蒙皮网格 {entry['name']} 权重归一化",
                  abs(entry["weightSum"]["min"] - 1.0) < 5e-3 and abs(entry["weightSum"]["max"] - 1.0) < 5e-3,
                  entry["weightSum"])
            check(f"蒙皮网格 {entry['name']} 无未赋权顶点", entry["unweightedVertices"] == 0, entry["unweightedVertices"])
        meshes.append(entry)

    animations = []
    for animation in gltf.get("animations", []):
        channels = animation["channels"]
        targets = {}
        for channel in channels:
            target = channel["target"]
            node_name = names[target["node"]]
            targets.setdefault(node_name, []).append(target["path"])
        duration = 0.0
        for sampler in animation["samplers"]:
            acc = gltf["accessors"][sampler["input"]]
            if acc.get("max"):
                duration = max(duration, float(acc["max"][0]))
        animations.append({
            "name": animation.get("name", ""),
            "duration": round(duration, 4),
            "channels": len(channels),
            "targets": {key: sorted(value) for key, value in sorted(targets.items())},
        })

    # Semantic mapping resolved against the real names.
    mapping = {}
    for key, candidates in SEMANTIC.items():
        resolved = [name for name in candidates if name in joint_names]
        mapping[key] = {"bone": resolved[0] if resolved else None, "candidates": candidates, "resolved": resolved}
    eye = next((mesh for mesh in meshes if mesh["name"] == "Eye_L"), None)
    mouth = next((mesh for mesh in meshes if mesh["name"] == "Mouth"), None)
    for side in ("L", "R"):
        target_mesh = next((mesh for mesh in meshes if mesh["name"] == f"Eye_{side}"), None)
        mapping["blinkLeft" if side == "L" else "blinkRight"] = {
            "mesh": target_mesh["name"] if target_mesh else None,
            "target": "blink" if target_mesh and "blink" in target_mesh["morphTargets"] else None,
            "morphTargets": target_mesh["morphTargets"] if target_mesh else [],
        }
    mapping["mouthOpen"] = {"morphTargets": mouth["morphTargets"] if mouth else [],
                            "preferred": next((t for t in ["aa", "oh", "surprised"] if mouth and t in mouth["morphTargets"]), None)}
    mapping["mouthInk"] = {"mesh": "Mouth", "innerMesh": "MouthInner" if any(m["name"] == "MouthInner" for m in meshes) else None}

    wireframe = {
        "asset": {
            "file": str(glb),
            "bytes": len(raw),
            "sha256": hashlib.sha256(raw).hexdigest().upper(),
            "generator": gltf["asset"].get("generator"),
            "gltfVersion": gltf["asset"].get("version"),
            "exportedBy": "Blender glTF 2.0 (Y-up, front +Z)",
        },
        "counts": {
            "nodes": len(nodes),
            "meshes": len(meshes),
            "skins": len(gltf.get("skins", [])),
            "bones": len(joint_names),
            "materials": len(gltf.get("materials", [])),
            "animations": len(animations),
            "morphTargets": {mesh["name"]: len(mesh["morphTargets"]) for mesh in meshes if mesh["morphTargets"]},
        },
        "bones": bones,
        "meshes": meshes,
        "animations": animations,
        "semanticMapping": mapping,
        "checks": checks,
        "passed": all(item["ok"] for item in checks),
        "generatedBy": "source/build_rig_manifest.py",
    }

    # Structural expectations that V0.2 depends on.
    check("骨骼数量为 23", len(joint_names) == 23, len(joint_names))
    # 22 since V0.2: MouthInner (the cream patch that punches the mouth interior) was
    # added next to the 21 original meshes; every mesh must be skinned to the same rig.
    check("22 个蒙皮网格全部蒙皮", all(mesh["skinned"] for mesh in meshes) and len(meshes) == 22, len(meshes))
    check("耳骨三段齐全",
          {"Ear_L_Base", "Ear_L_Mid", "Ear_L_Tip", "Ear_R_Base", "Ear_R_Mid", "Ear_R_Tip"} <= set(joint_names), None)
    check("眼/嘴 morph target 数量正确",
          [len(m["morphTargets"]) for m in meshes if m["name"] in ("Eye_L", "Eye_R", "Mouth")] == [6, 6, 11],
          [len(m["morphTargets"]) for m in meshes if m["name"] in ("Eye_L", "Eye_R", "Mouth")])
    check("存在 Idle/Blink/EarWiggle/Happy/Sleep 五个片段",
          {anim["name"] for anim in animations} >= {"Idle", "Blink", "EarWiggle", "Happy", "Sleep"},
          [anim["name"] for anim in animations])
    wireframe["passed"] = all(item["ok"] for item in checks)

    OUT.write_text(json.dumps(wireframe, ensure_ascii=False, indent=2), encoding="utf-8")
    failures = [item for item in checks if not item["ok"]]
    print(json.dumps({"manifest": str(OUT), "passed": not failures, "checks": len(checks),
                      "failures": failures, "bones": len(joint_names), "meshes": len(meshes),
                      "animations": [anim["name"] for anim in animations]}, ensure_ascii=False))
    return 0 if not failures else 1


if __name__ == "__main__":
    raise SystemExit(main())
