"""Arrange genuine, unscaled runtime screenshots; do not redraw the character."""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont
ROOT = Path(__file__).resolve().parents[4]
ARTIFACTS = ROOT / "desktop-companion" / "tests" / "artifacts" / "animation"
OUT = ROOT / "assets" / "avatars" / "usagi" / "validation" / "animation" / "runtime-poses.png"
image = Image.new("RGB", (664, 440), "#f3f0eb")
draw = ImageDraw.Draw(image)
font = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 17)
small = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 13)
draw.text((16, 10), "Usagi | Actual runtime captures", fill="#35303d", font=font)
for i, (name, label) in enumerate([("idle", "Idle"), ("happy", "Happy - airborne"), ("sleep", "Sleep - resting")]):
    shot = Image.open(ARTIFACTS / f"{name}.png").convert("RGB")
    assert shot.size == (200, 324)
    x = 16 + i * 216
    draw.text((x, 42), label, fill="#53485e", font=small)
    image.paste(shot, (x, 68))
draw.text((16, 410), "200 x 324 window unchanged | Existing mesh / skin / materials preserved", fill="#645e69", font=small)
image.save(OUT)
print(OUT)
