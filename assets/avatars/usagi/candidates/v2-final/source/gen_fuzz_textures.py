"""Generate seamless micro-fuzz normal + roughness maps.

Why synthetic instead of a per-mesh bake: the plush shells had no UVs at all and
Smart/Sphere unwrapping gives per-island non-uniform texel density, which makes a
tiling detail map look patchy. A periodic (integer-frequency) noise field is
exactly tileable, band-limited (so no per-pixel white-noise "dirt"), and can be
applied through uniform box-projected UVs. Same PNG is used by Blender and by
Three.js, so what is authored is what ships.
"""
import numpy as np
from PIL import Image
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "textures"
OUT.mkdir(parents=True, exist_ok=True)

N = 512
rng = np.random.default_rng(20261202)
yy, xx = np.mgrid[0:N, 0:N]
u = xx / N
v = yy / N


def periodic_field(fmin, fmax, count, falloff, seed):
    """Sum of integer-frequency sinusoids -> perfectly tileable, band-limited."""
    r = np.random.default_rng(seed)
    h = np.zeros((N, N), dtype=np.float64)
    for _ in range(count):
        fx = r.integers(fmin, fmax + 1)
        fy = r.integers(fmin, fmax + 1)
        # skip the DC term and ultra-low diagonals to avoid a visible axis bias
        if fx == 0 and fy == 0:
            continue
        phase = r.uniform(0, 2 * np.pi)
        amp = 1.0 / (np.hypot(fx, fy) ** falloff)
        h += amp * np.sin(2 * np.pi * (fx * u + fy * v) + phase)
    h -= h.min()
    h /= max(h.max(), 1e-9)
    return h


# --- height field: fibrous mid/high-frequency grain, no low-frequency blotches ---
height = periodic_field(8, 64, 90, falloff=0.85, seed=7)

# Gradient with wrap-around so the tile edge stays continuous.
dhdx = (np.roll(height, -1, axis=1) - np.roll(height, 1, axis=1)) * 0.5 * N
dhdy = (np.roll(height, -1, axis=0) - np.roll(height, 1, axis=0)) * 0.5 * N

# Very low strength: reads as micro-fibre scatter, never as bumpy plastic.
STRENGTH = 0.0038
nx = -dhdx * STRENGTH
ny = -dhdy * STRENGTH
nz = np.ones_like(nx)
length = np.sqrt(nx * nx + ny * ny + nz * nz)
nx, ny, nz = nx / length, ny / length, nz / length

normal_rgb = np.stack([(nx + 1) * 0.5, (ny + 1) * 0.5, (nz + 1) * 0.5], axis=-1)
normal_img = Image.fromarray((np.clip(normal_rgb, 0, 1) * 255).astype(np.uint8), "RGB")
normal_img.save(OUT / "fuzz-normal.png", optimize=True)

# --- roughness: tight band around a matte value, gentle variation only ---
rough_field = periodic_field(4, 24, 24, falloff=0.9, seed=31)
rough = 0.915 + (rough_field - 0.5) * 0.115         # 0.8575 .. 0.9725
rough = np.clip(rough, 0, 1)
rough_rgb = np.stack([rough, rough, rough], axis=-1)
Image.fromarray((rough_rgb * 255).astype(np.uint8), "RGB").save(
    OUT / "fuzz-roughness.png", optimize=True)

tilt = np.degrees(np.arccos(np.clip(nz, -1, 1))).max()
print(f"FUZZ_OK normal={normal_img.size} roughness={rough.size}")
print(f"  max normal tilt = {tilt:.1f} deg (subtle by design)")
print(f"  roughness range = {rough.min():.3f} .. {rough.max():.3f}")
print(f"  sizes: normal={(OUT/'fuzz-normal.png').stat().st_size/1024:.1f}KB "
      f"rough={(OUT/'fuzz-roughness.png').stat().st_size/1024:.1f}KB")

# seam check: compare opposite edges, must be near-identical for a seamless tile
edge_lr = np.abs(normal_img_arr_lr := np.abs(np.asarray(normal_img)[:, 0].astype(int) -
                                             np.asarray(normal_img)[:, -1].astype(int))).mean()
edge_tb = np.abs(np.asarray(normal_img)[0, :].astype(int) -
                 np.asarray(normal_img)[-1, :].astype(int)).mean()
print(f"  seam delta L/R={edge_lr:.1f} T/B={edge_tb:.1f} (0 = perfectly seamless)")
