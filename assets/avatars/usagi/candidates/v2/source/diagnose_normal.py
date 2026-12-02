"""Numerical analysis of belly shading: profile curvature + vertex normals."""
import bpy, json, math
from pathlib import Path
from mathutils import Vector
ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-B.blend"))
body = bpy.data.objects["UsagiBody"]

# Sample front-facing vertices by height band; look for normal discontinuities
# that would read as a horizontal crease under directional light.
bands = {}
for v in body.data.vertices:
    co = v.co
    z = co.z
    if co.y < -0.1:  # front surface only
        key = round(z * 10) / 10
        bands.setdefault(key, []).append(v.normal.copy())

rows = []
for z in sorted(bands):
    normals = bands[z]
    avg = sum(normals, Vector((0,0,0))) / len(normals)
    ny = avg.y  # front-face normal's Y (pointing toward viewer)
    nz = avg.z
    rows.append({"z": round(z,2), "n": len(normals), "avg_ny": round(ny,3), "avg_nz": round(nz,3)})

# Find bands where nz jumps (a crease shows as abrupt nz sign/change)
print("=== NORMAL_BANDS (z, count, avg_ny, avg_nz) ===")
for r in rows:
    if 0.5 <= r["z"] <= 1.8:
        print(f"  z={r['z']:.2f} n={r['n']:3d} ny={r['avg_ny']:.3f} nz={r['avg_nz']:+.3f}")

# Profile curvature from the build script constants (parsed manually)
PROFILE = [
    (0.16,0.03),(0.20,0.39),(0.28,0.55),(0.43,0.68),(0.65,0.78),
    (0.86,0.88),(1.04,1.00),(1.28,1.075),(1.50,1.10),(1.74,1.045),
    (1.94,0.93),(2.12,0.75),(2.26,0.48),(2.32,0.22),(2.34,0.003),
]
print("=== PROFILE dx/dz (slope between knots) ===")
for (z1,x1),(z2,x2) in zip(PROFILE, PROFILE[1:]):
    slope = (x2-x1)/(z2-z1)
    print(f"  z={z1:.2f}->{z2:.2f}: dx/dz={slope:+.3f}")

# Check for degenerate faces / non-manifold-ish normal flips
degenerate = 0
for p in body.data.polygons:
    if p.area < 1e-6:
        degenerate += 1
print("DEGENERATE_FACES:", degenerate)
print("TOTAL_FACES:", len(body.data.polygons))
