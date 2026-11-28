"""Validate exported animation channels and preserve geometry against the v2 baseline."""
from pathlib import Path
import hashlib
import json
import math
import struct

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "validation" / "animation"

def load(path):
    raw = path.read_bytes()
    size = struct.unpack_from("<I", raw, 12)[0]
    doc = json.loads(raw[20:20 + size])
    binary = raw[28 + size:]
    return doc, binary

def accessor(doc, binary, index):
    acc = doc["accessors"][index]
    view = doc["bufferViews"][acc["bufferView"]]
    sizes = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}
    formats = {5121: "B", 5123: "H", 5125: "I", 5126: "f"}
    fmt = formats[acc["componentType"]]
    width = sizes[acc["type"]]
    item_size = struct.calcsize("<" + fmt * width)
    start = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
    stride = view.get("byteStride", item_size)
    return [struct.unpack_from("<" + fmt * width, binary, start + i * stride) for i in range(acc["count"])]

doc, binary = load(ROOT / "export" / "usagi.glb")
old, old_binary = load(OUT / "usagi-before-animation.glb")
checks = []
def check(name, ok, detail=None):
    checks.append({"name": name, "passed": bool(ok), "detail": detail})

check("exactly-five-named-clips", {a["name"] for a in doc.get("animations", [])} == {"Idle", "Blink", "EarWiggle", "Happy", "Sleep"})
check("23-skin-joints-preserved", len(doc["skins"][0]["joints"]) == 23)
check("materials-unchanged", doc.get("materials") == old.get("materials"))
check("inverse-bind-matrices-unchanged", accessor(doc, binary, doc["skins"][0]["inverseBindMatrices"]) == accessor(old, old_binary, old["skins"][0]["inverseBindMatrices"]))
check("neutral-initial-morphs", all(abs(w) < 1e-7 for mesh in doc["meshes"] for w in mesh.get("weights", [])))
check("node-names-preserved", [n.get("name") for n in doc["nodes"]] == [n.get("name") for n in old["nodes"]])
# Compare decoded attribute values, not binary offsets, since new animation buffers shift offsets.
old_meshes = {m["name"]: m for m in old["meshes"]}
for mesh in doc["meshes"]:
    prior = old_meshes[mesh["name"]]
    check(f"primitive-count:{mesh['name']}", len(mesh["primitives"]) == len(prior["primitives"]))
    for i, prim in enumerate(mesh["primitives"]):
        prev = prior["primitives"][i]
        for attr in ["POSITION", "NORMAL", "JOINTS_0", "WEIGHTS_0"]:
            check(f"unchanged:{mesh['name']}:{i}:{attr}", accessor(doc, binary, prim["attributes"][attr]) == accessor(old, old_binary, prev["attributes"][attr]))
        check(f"unchanged:{mesh['name']}:{i}:indices", accessor(doc, binary, prim["indices"]) == accessor(old, old_binary, prev["indices"]))
    check(f"morph-names:{mesh['name']}", mesh.get("extras", {}).get("targetNames", []) == prior.get("extras", {}).get("targetNames", []))
    # Full shape-key position deltas are preserved as well.
    for i, prim in enumerate(mesh["primitives"]):
        for t, target in enumerate(prim.get("targets", [])):
            check(f"morph-deltas:{mesh['name']}:{i}:{t}", accessor(doc, binary, target["POSITION"]) == accessor(old, old_binary, prior["primitives"][i]["targets"][t]["POSITION"]))

manifest = []
expected = {"Idle": 4, "Blink": .2, "EarWiggle": 1.2, "Happy": 1.4, "Sleep": 4}
for animation in doc.get("animations", []):
    channels = []
    duration = 0
    for channel in animation["channels"]:
        sampler = animation["samplers"][channel["sampler"]]
        times = [r[0] for r in accessor(doc, binary, sampler["input"])]
        values = accessor(doc, binary, sampler["output"])
        duration = max(duration, max(times))
        node = channel["target"]["node"]
        name = doc["nodes"][node].get("name")
        path = channel["target"]["path"]
        samples = values
        if path == "weights":
            mesh = doc["meshes"][doc["nodes"][node]["mesh"]]
            morph_names = mesh.get("extras", {}).get("targetNames", [])
            width = len(morph_names)
            samples = [tuple(row[0] for row in values[i * width:(i + 1) * width]) for i in range(len(times))]
            expected_morph = {"Blink": "blink", "Happy": "happy", "Sleep": "sleepy"}.get(animation["name"])
            if expected_morph in morph_names:
                peak = max(s[morph_names.index(expected_morph)] for s in samples)
                check(f"authored-morph-peak:{animation['name']}:{name}", peak >= .85, peak)
        moving = any(any(abs(a - b) > 1e-5 for a, b in zip(v, samples[0])) for v in samples[1:])
        if animation["name"] in {"Idle", "Sleep"}:
            check(f"seamless-loop:{animation['name']}:{name}:{path}", all(abs(a - b) < 1e-4 for a, b in zip(samples[0], samples[-1])))
        channels.append({"node": name, "path": path, "animated": moving, "keys": len(times)})
        check(f"finite:{animation['name']}:{name}:{path}", all(math.isfinite(v) for row in values for v in row))
        check(f"ordered-time:{animation['name']}:{name}:{path}", all(a < b for a, b in zip(times, times[1:])))
        if path != "weights":
            check(f"only-bones-transform:{animation['name']}:{name}:{path}", node in doc["skins"][0]["joints"])
    clip = {"name": animation["name"], "duration": duration, "channels": channels}
    manifest.append(clip)
    check(f"duration:{animation['name']}", abs(duration - expected[animation["name"]]) < .002, duration)
    check(f"has-real-movement:{animation['name']}", any(c["animated"] for c in channels))
    if animation["name"] == "Happy":
        check("jump-root-translation", any(c["node"] == "UsagiRoot" and c["path"] == "translation" and c["animated"] for c in channels))
    if animation["name"] == "Sleep":
        root_rotation = [c for c in channels if c["node"] == "UsagiRoot" and c["path"] == "rotation"]
        check("sleep-has-root-pose", bool(root_rotation))

report = {"passed": all(c["passed"] for c in checks), "checks": checks,
          "clips": manifest, "glbSHA256": hashlib.sha256((ROOT / "export" / "usagi.glb").read_bytes()).hexdigest()}
(OUT / "animation-asset.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
(OUT / "clip-contract.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2), encoding="utf-8")
print(json.dumps({"passed": report["passed"], "checks": len(checks), "failures": [c for c in checks if not c["passed"]], "clips": [{"name": c["name"], "duration": c["duration"], "channels": len(c["channels"])} for c in manifest]}, ensure_ascii=False))
raise SystemExit(0 if report["passed"] else 1)
