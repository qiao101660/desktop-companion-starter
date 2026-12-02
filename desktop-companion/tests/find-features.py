"""Locate dark feature clusters (eyes, mouth) in a screenshot.

Prints the centroid and pixel count of every dark blob inside the character
area, so facial features can be verified without viewing the image.
"""
from __future__ import annotations

import sys
from collections import deque
from pathlib import Path

from PIL import Image

path = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent / "artifacts" / "idle-a.png"
image = Image.open(path).convert("RGB")
width, height = image.size
px = image.load()

# Character area only: below the top bar, above the mood/HUD bars.
Y0, Y1 = 60, 596
X0, X1 = 40, width - 40

dark = set()
for y in range(Y0, Y1):
    for x in range(X0, X1):
        r, g, b = px[x, y]
        if r + g + b < 300 and abs(r - g) < 40 and abs(g - b) < 40:
            dark.add((x, y))

seen = set()
blobs = []
for cell in dark:
    if cell in seen:
        continue
    queue = deque([cell])
    seen.add(cell)
    members = []
    while queue:
        x, y = queue.popleft()
        members.append((x, y))
        for dx in (-1, 0, 1):
            for dy in (-1, 0, 1):
                neighbour = (x + dx, y + dy)
                if neighbour in dark and neighbour not in seen:
                    seen.add(neighbour)
                    queue.append(neighbour)
    if len(members) < 25:
        continue
    xs = [m[0] for m in members]
    ys = [m[1] for m in members]
    blobs.append({
        "pixels": len(members),
        "centroid": (round(sum(xs) / len(xs)), round(sum(ys) / len(ys))),
        "bbox": [min(xs), min(ys), max(xs), max(ys)],
        "size": [max(xs) - min(xs) + 1, max(ys) - min(ys) + 1],
    })

blobs.sort(key=lambda blob: -blob["pixels"])
print(f"image {width}x{height}, dark pixels {len(dark)}, blobs >=25px: {len(blobs)}")
for blob in blobs[:8]:
    print(" ", blob)
