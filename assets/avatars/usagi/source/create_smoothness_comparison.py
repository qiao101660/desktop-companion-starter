"""Compose the v2.1 / v2.2 previews into one before/after sheet.

The numeric smoothness audit (`verify_smoothness.py`) proves the geometry change,
but the complaint was visual, so the two front renders (and a 2x face crop) are
placed side by side for a human to judge.

Usage:
  python source/create_smoothness_comparison.py --before <dir with v2.1 front.png>
"""
from __future__ import annotations

import argparse
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1]
RENDERS = ROOT / "validation" / "renders"
OUT = ROOT / "validation" / "comparison" / "smoothness-v2.1-vs-v2.2.png"
FACE_CROP = (250, 300, 500, 560)  # eyes, brows, mouth region of the 720x900 render


def load(path: Path, size: tuple[int, int]) -> Image.Image:
    image = Image.open(path).convert("RGBA")
    if image.size != size:
        image = image.resize(size, Image.LANCZOS)
    return image


def label(draw: ImageDraw.ImageDraw, text: str, xy: tuple[int, int]) -> None:
    draw.rectangle([xy[0] - 6, xy[1] - 4, xy[0] + 8 * len(text) + 4, xy[1] + 14], fill=(24, 24, 28, 210))
    draw.text(xy, text, fill=(255, 246, 214, 255))


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--before", required=True, help="directory containing the v2.1 front.png")
    args = parser.parse_args()

    before_front = Path(args.before) / "front.png"
    after_front = RENDERS / "front.png"
    for path in (before_front, after_front):
        if not path.exists():
            raise SystemExit(f"missing render: {path}")

    size = (520, 650)
    before = load(before_front, size)
    after = load(after_front, size)

    face_size = (420, 440)
    before_face = load(before_front, (720, 900)).crop(FACE_CROP).resize(face_size, Image.LANCZOS)
    after_face = load(after_front, (720, 900)).crop(FACE_CROP).resize(face_size, Image.LANCZOS)

    pad = 18
    width = pad * 3 + size[0] * 2
    height = pad * 4 + size[1] + face_size[1]
    sheet = Image.new("RGBA", (width, height), (250, 248, 244, 255))
    sheet.alpha_composite(before, (pad, pad))
    sheet.alpha_composite(after, (pad * 2 + size[0], pad))
    sheet.alpha_composite(before_face, (pad, pad * 2 + size[1]))
    sheet.alpha_composite(after_face, (pad * 2 + size[0], pad * 2 + size[1]))

    draw = ImageDraw.Draw(sheet)
    label(draw, "v2.1 faceted", (pad + 8, pad + 8))
    label(draw, "v2.2 smooth", (pad * 2 + size[0] + 8, pad + 8))
    label(draw, "face 2x", (pad + 8, pad * 2 + size[1] + 8))
    label(draw, "face 2x", (pad * 2 + size[0] + 8, pad * 2 + size[1] + 8))

    OUT.parent.mkdir(parents=True, exist_ok=True)
    sheet.convert("RGB").save(OUT, quality=95)
    print(f"wrote {OUT} ({width}x{height})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
