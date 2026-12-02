"""Print a coarse text silhouette of the captured screenshots.

Useful when an image cannot be viewed directly: yellow/pink/ink/background are
mapped to characters so the rendered character can be inspected as text.
"""
from __future__ import annotations

import sys
from pathlib import Path

from PIL import Image

ARTIFACTS = Path(__file__).resolve().parent / "artifacts"
NAMES = sys.argv[1:] or ["idle-a", "happy", "sleepy", "vrm"]


def classify(pixel):
    r, g, b = pixel
    if r > 200 and g > 165 and b < 170 and r - b > 40:
        return "Y"
    if r > 195 and b > 140 and r - g > 15 and g < r - 8:
        return "P"
    if r + g + b < 300:
        return "#"
    if r > 235 and g > 235 and b > 235:
        return " "
    return "."


for name in NAMES:
    path = ARTIFACTS / f"{name}.png"
    if not path.exists():
        print(f"missing {path}")
        continue
    image = Image.open(path).convert("RGB")
    width, height = image.size
    cols, rows = 56, 34
    print(f"===== {name} ({width}x{height}) =====")
    for row in range(rows):
        line = []
        for col in range(cols):
            box = image.crop(
                (
                    int(col * width / cols),
                    int(row * height / rows),
                    int((col + 1) * width / cols),
                    int((row + 1) * height / rows),
                )
            )
            counts: dict[str, int] = {}
            for pixel in box.getdata():
                symbol = classify(pixel)
                counts[symbol] = counts.get(symbol, 0) + 1
            line.append(max(counts.items(), key=lambda item: item[1])[0])
        print("".join(line))
    print()
