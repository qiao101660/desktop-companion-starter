"""Print raw min/max of morph target accessors (are they deltas or absolute?)."""
from __future__ import annotations

import json
import struct
from pathlib import Path

GLB = Path(__file__).resolve().parents[1] / "export" / "usagi.glb"
data = GLB.read_bytes()
offset, gltf = 12, None
while offset < len(data):
    length, chunk_type = struct.unpack_from("<II", data, offset)
    if chunk_type == 0x4E4F534A:
        gltf = json.loads(data[offset + 8: offset + 8 + length].decode("utf-8"))
    offset += 8 + length

nodes = gltf["nodes"]
meshes = gltf["meshes"]
accessors = gltf["accessors"]

for name in ["Eye_L", "Mouth"]:
    index = next(i for i, node in enumerate(nodes) if node.get("name") == name)
    mesh = meshes[nodes[index]["mesh"]]
    primitive = mesh["primitives"][0]
    target_names = (mesh.get("extras") or {}).get("targetNames") or []
    base = accessors[primitive["attributes"]["POSITION"]]
    print(f"== {name} base min={[round(v, 3) for v in base['min']]} max={[round(v, 3) for v in base['max']]}")
    for slot, target in enumerate(primitive["targets"]):
        accessor = accessors[target["POSITION"]]
        print(
            f"   {target_names[slot]:10s} min={[round(v, 3) for v in accessor['min']]}"
            f" max={[round(v, 3) for v in accessor['max']]}"
        )
