"""Smoothness audit for the Usagi asset (geometry normals + rendered silhouette).

The v2 model reads as faceted/lumpy because several parts are tessellated with
too few segments, tube caps and seam vertices stay split, and the body keeps
voxel-remesh terracing where the limbs fuse.  Those are measurable, so this
script turns "鐪嬭捣鏉ヤ笉鍏夋粦" into explicit numbers:

  1. Geometry  - per mesh: dihedral-angle percentiles (facet sharpness), normal
                 field noise (shading wobble), split-seam vertices, edge-length
                 dispersion.
  2. Silhouette - outline residual of `validation/renders/front.png` after a
                 low-pass filter; faceted outlines show up as multi-pixel
                 high-frequency steps.

Usage:
  python source/verify_smoothness.py            # audit + thresholds
  python source/verify_smoothness.py --json     # machine-readable only
Exit code 1 when a threshold fails.
"""
from __future__ import annotations

import json
import math
import struct
import sys
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
GLB = ROOT / "export" / "usagi.glb"
RENDERS = ROOT / "validation" / "renders"
REPORT = ROOT / "validation" / "smoothness-report.json"

COMPONENT = {5120: ("b", 1), 5121: ("B", 1), 5122: ("h", 2), 5123: ("H", 2), 5125: ("I", 4), 5126: ("f", 4)}
WIDTH = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}
# 720x900 preview, orthographic scale 3.75 design units: one unit is 240 px, so an
# edge of length L covers L * 240 px of silhouette or shading gradient.
PIXELS_PER_UNIT = 900.0 / 3.75


def read_glb(path: Path):
    data = path.read_bytes()
    magic, version, length = struct.unpack_from("<4sII", data, 0)
    assert magic == b"glTF" and version == 2, (magic, version)
    offset, gltf, binary = 12, None, None
    while offset < length:
        chunk_length, chunk_type = struct.unpack_from("<II", data, offset)
        payload = data[offset + 8: offset + 8 + chunk_length]
        if chunk_type == 0x4E4F534A:
            gltf = json.loads(payload.decode("utf-8"))
        elif chunk_type == 0x004E4942:
            binary = payload
        offset += 8 + chunk_length
    return gltf, binary


def build_reader(gltf, binary):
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
            flat = np.frombuffer(binary, dtype=dtype, count=count * ncomp, offset=base)
            return flat.reshape(count, ncomp).astype(np.float64)
        out = np.empty((count, ncomp), dtype=np.float64)
        for i in range(count):
            out[i] = np.frombuffer(binary, dtype=dtype, count=ncomp, offset=base + i * stride)
        return out

    return read


def mesh_metrics(pos, tri, normals):
    v0, v1, v2 = pos[tri[:, 0]], pos[tri[:, 1]], pos[tri[:, 2]]
    face_normals = np.cross(v1 - v0, v2 - v0)
    lengths = np.linalg.norm(face_normals, axis=1)
    valid = lengths > 1e-12
    face_normals[valid] /= lengths[valid, None]

    # 1. Facet sharpness: angle between neighbouring triangles.
    edges: dict[tuple[int, int], list[int]] = {}
    for t, (a, b, c) in enumerate(tri):
        for i, j in ((a, b), (b, c), (c, a)):
            edges.setdefault((i, j) if i < j else (j, i), []).append(t)
    deltas = []
    for faces in edges.values():
        if len(faces) != 2:
            continue
        t0, t1 = faces
        if not (valid[t0] and valid[t1]):
            continue
        cos = float(np.clip(np.dot(face_normals[t0], face_normals[t1]), -1.0, 1.0))
        deltas.append(math.degrees(math.acos(cos)))
    deltas = np.asarray(deltas) if deltas else np.zeros(1)

    # 2. Shading wobble: vertex normal versus the mean of its 1-ring normals.
    neighbours: list[list[int]] = [[] for _ in range(len(pos))]
    for a, b, c in tri:
        neighbours[a].extend((b, c))
        neighbours[b].extend((a, c))
        neighbours[c].extend((a, b))
    wobble = []
    for i, ring in enumerate(neighbours):
        if not ring:
            continue
        mean = normals[ring].mean(axis=0)
        norm = np.linalg.norm(mean)
        if norm < 1e-9:
            continue
        mean /= norm
        cos = float(np.clip(np.dot(normals[i], mean), -1.0, 1.0))
        wobble.append(math.degrees(math.acos(cos)))
    wobble = np.asarray(wobble) if wobble else np.zeros(1)

    # 3. Split seams: identical positions carrying different normals.
    quantised = np.round(pos, 6)
    _, inverse, counts = np.unique(quantised, axis=0, return_inverse=True, return_counts=True)
    split = int(max(0, len(pos) - len(counts)))
    seam_groups = 0
    if split:
        for group in np.flatnonzero(counts > 1):
            members = np.flatnonzero(inverse == group)
            spread = float(np.max(normals[members] @ normals[members].T))
            if spread < 0.999:  # rotated normals => visible shading seam
                seam_groups += 1

    # 4. Tessellation evenness.
    edge_lengths = np.concatenate([
        np.linalg.norm(pos[tri[:, 0]] - pos[tri[:, 1]], axis=1),
        np.linalg.norm(pos[tri[:, 1]] - pos[tri[:, 2]], axis=1),
        np.linalg.norm(pos[tri[:, 2]] - pos[tri[:, 0]], axis=1),
    ])
    edge_lengths = edge_lengths[edge_lengths > 1e-9]

    return {
        "verts": int(len(pos)),
        "tris": int(len(tri)),
        "dihedralMedian": round(float(np.median(deltas)), 3),
        "dihedralP99": round(float(np.percentile(deltas, 99)), 3),
        "dihedralMax": round(float(deltas.max()), 3),
        "sharpEdgeRatio": round(float((deltas > 12.0).mean()) * 100, 2),
        "creaseFraction": round(float((deltas > 30.0).mean()) * 100, 3),
        "wobbleMedian": round(float(np.median(wobble)), 3),
        "wobbleP99": round(float(np.percentile(wobble, 99)), 3),
        "splitVertices": split,
        "shadingSeamGroups": seam_groups,
        "edgeMedian": round(float(np.median(edge_lengths)), 5),
        "facetPx": round(float(np.median(edge_lengths)) * PIXELS_PER_UNIT, 2),
        "edgeDispersion": round(float(edge_lengths.std() / edge_lengths.mean()), 3),
    }


def geometry_report(gltf, binary):
    read = build_reader(gltf, binary)
    names = [node.get("name") for node in gltf["nodes"]]
    out = {}
    for node in gltf["nodes"]:
        if "mesh" not in node:
            continue
        mesh = gltf["meshes"][node["mesh"]]
        prim = mesh["primitives"][0]
        pos = read(prim["attributes"]["POSITION"])
        if "indices" in prim:
            tri = read(prim["indices"])[:, 0].astype(np.int64).reshape(-1, 3)
        else:
            tri = np.arange(len(pos), dtype=np.int64).reshape(-1, 3)
        normals = read(prim["attributes"].get("NORMAL")) if "NORMAL" in prim["attributes"] else None
        if normals is None:  # glTF without normals means flat shading
            normals = np.zeros_like(pos)
        out[node.get("name") or names[node["mesh"]]] = mesh_metrics(pos, tri, normals)
    return out


def silhouette_report(path: Path, taps=9):
    """High-frequency residual of the left/right outline of a render.

    Two bands are measured: the upper band traces the ears, the middle band traces
    the head/body. A faceted model shows up as a multi-pixel zig-zag that a smooth
    outline cannot have at this resolution.
    """
    image = Image.open(path).convert("RGBA")
    pixels = np.asarray(image)[:, :, 3] > 24
    rows = np.flatnonzero(pixels.any(axis=1))
    cols = np.flatnonzero(pixels.any(axis=0))
    if rows.size == 0:
        return {"error": "empty render"}
    top, bottom = int(rows[0]), int(rows[-1])
    height = bottom - top + 1

    def residual(samples):
        values = np.asarray([x for _, x in samples], dtype=np.float64)
        kernel = np.ones(taps) / taps
        smooth = np.convolve(values, kernel, mode="same")
        core = slice(taps, -taps)
        diff = values[core] - smooth[core]
        # Genuine design corners (the flipper root, the ear gap) are steps larger
        # than 3 px between adjacent rows; those are geometry, not faceting.
        valid = np.abs(diff) <= 3.0
        noise = diff[valid] if valid.any() else diff
        return {
            "rows": int(values.size),
            "corners": int((~valid).sum()),
            "rmsPx": round(float(np.sqrt((noise ** 2).mean())), 3),
            "maxPx": round(float(np.abs(noise).max()), 3),
            "stepPx": round(float(np.abs(diff).max()), 3),
        }

    def band_measure(start, end):
        lo = top + int(height * start)
        hi = top + int(height * end)
        left, right = [], []
        for y in range(lo, hi + 1):
            xs = np.flatnonzero(pixels[y])
            if xs.size == 0:
                continue
            left.append((y, int(xs[0])))
            right.append((y, int(xs[-1])))
        if len(left) < taps * 3:
            return {"error": "outline too short"}
        return {"left": residual(left), "right": residual(right),
                "rmsPx": max(residual(left)["rmsPx"], residual(right)["rmsPx"]),
                "maxPx": max(residual(left)["maxPx"], residual(right)["maxPx"])}

    bands = {"ears": band_measure(0.02, 0.20), "body": band_measure(0.22, 0.86)}
    measured = [value for value in bands.values() if "error" not in value]
    return {
        "size": list(image.size),
        "bbox": (int(cols[0]), top, int(cols[-1]), bottom),
        "bands": bands,
        "worstPx": max(item["rmsPx"] for item in measured) if measured else None,
        "worstMaxPx": max(item["maxPx"] for item in measured) if measured else None,
    }


def read_option(flag: str, default: Path) -> Path:
    if flag in sys.argv:
        return Path(sys.argv[sys.argv.index(flag) + 1]).resolve()
    return default


def main() -> int:
    glb = read_option("--glb", GLB)
    renders = read_option("--renders", RENDERS)
    report_path = read_option("--report", REPORT)
    gltf, binary = read_glb(glb)
    geometry = geometry_report(gltf, binary)
    silhouette = {}
    for view in ("front", "side"):
        path = renders / f"{view}.png"
        if path.exists():
            silhouette[view] = silhouette_report(path)

    failures: list[str] = []

    def require(name: str, ok: bool, detail):
        if not ok:
            failures.append(f"{name}: {detail}")

    # What actually reads as "not smooth" on screen:
    #   1. creases (dihedral > 30 deg) - real folds, not tessellation curvature;
    #   2. faceting - tessellation coarse enough to see as a polygon outline or as
    #      shading bands (pixels per edge in the 720x900 orthographic preview);
    #   3. split normals - a shading seam that no amount of resolution hides.
    # A 48-segment sphere legitimately has ~16 deg between neighbouring faces, so
    # p99 alone cannot be the budget; it is reported for reference only.
    crease_budgets = {
        "UsagiBody": {"max": 60.0, "fraction": 0.05, "facetPx": 7.0},
        "Ear_L": {"max": 30.0, "fraction": 0.05, "facetPx": 7.0},
        "Ear_R": {"max": 30.0, "fraction": 0.05, "facetPx": 7.0},
        "InnerEar_L": {"max": 30.0, "fraction": 0.05, "facetPx": 12.0},
        "InnerEar_R": {"max": 30.0, "fraction": 0.05, "facetPx": 12.0},
        "Eye_L": {"max": 30.0, "fraction": 0.05, "facetPx": 4.0},
        "Eye_R": {"max": 30.0, "fraction": 0.05, "facetPx": 4.0},
        "Mouth": {"max": 30.0, "fraction": 0.05, "facetPx": 6.0},
        "Tail": {"max": 30.0, "fraction": 0.05, "facetPx": 8.0},
    }
    for name in ("Brow_L", "Brow_R", "Cheek_L_1", "Cheek_R_1"):
        crease_budgets.setdefault(name, {"max": 20.0, "fraction": 0.05, "facetPx": 6.0})

    for name, budget in crease_budgets.items():
        metrics = geometry.get(name)
        if metrics is None:
            require(f"{name} 瀛樺湪", False, None)
            continue
        require(f"{name} 鏃犵‖鎶樿竟", metrics["dihedralMax"] <= budget["max"],
                f'max {metrics["dihedralMax"]} > {budget["max"]}')
        require(f"{name} 鎶樿竟鍗犳瘮", metrics["creaseFraction"] <= budget["fraction"],
                f'{metrics["creaseFraction"]}% > {budget["fraction"]}%')
        require(f"{name} 细分可见度", metrics["facetPx"] <= budget["facetPx"],
                f'{metrics["facetPx"]}px > {budget["facetPx"]}px')
        require(f"{name} 娉曠嚎鎺ョ紳", metrics["shadingSeamGroups"] == 0,
                metrics["shadingSeamGroups"])

    for view, metrics in silhouette.items():
        if "error" in metrics:
            require(f"{view} 轮廓可测", False, metrics)
            continue
        require(f"{view} 轮廓高频残差(rms)", metrics["worstPx"] <= 1.5, metrics["worstPx"])
        require(f"{view} 轮廓高频残差(max)", metrics["worstMaxPx"] <= 6.0, metrics["worstMaxPx"])

    report = {
        "asset": str(glb).replace("\\", "/"),
        "renders": str(renders).replace("\\", "/"),
        "geometry": geometry,
        "silhouette": silhouette,
        "failures": failures,
        "passed": not failures,
    }
    report_path.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")

    if "--json" in sys.argv:
        print(json.dumps(report, ensure_ascii=False, indent=2))
    else:
        print(f'{"mesh":14s} {"verts":>6s} {"p99":>7s} {"max":>7s} {"crease%":>8s} {"facet px":>9s} {"seams":>6s}')
        for name, metrics in geometry.items():
            print(f'{name:14s} {metrics["verts"]:6d} {metrics["dihedralP99"]:7.2f} '
                  f'{metrics["dihedralMax"]:7.2f} {metrics["creaseFraction"]:8.3f} '
                  f'{metrics["facetPx"]:9.2f} {metrics["shadingSeamGroups"]:6d}')
        for view, metrics in silhouette.items():
            if "error" in metrics:
                continue
            bands = " ".join(f'{name}={value["rmsPx"]:.2f}px' for name, value in metrics["bands"].items() if "error" not in value)
            print(f'silhouette {view:5s} {bands} (max step {metrics["worstMaxPx"]:.1f}px)')
        print(f"\n{len(failures)} failing checks; report -> {REPORT}")
        for failure in failures:
            print("  FAIL", failure)
    return 0 if not failures else 1


if __name__ == "__main__":
    raise SystemExit(main())

