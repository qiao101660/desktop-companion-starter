"""Create original fan-art proportion sketches for the Usagi blockout.

These are design diagrams, not official character sheets or traced artwork.
Run with the DSH bundled Python (Pillow 12.x).
"""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
REFERENCE = ROOT / "reference"
EXPRESSIONS = REFERENCE / "face-expressions"
EXPRESSIONS.mkdir(parents=True, exist_ok=True)

S = 2
W, H = 900, 1200
YELLOW = "#F6D46A"
YELLOW_SHADOW = "#E8BD53"
PINK = "#E8A2B2"
INK = "#332D2A"
PAPER = "#FFFDF9"
MUTED = "#857B6D"
FONT_PATH = r"C:\Windows\Fonts\msyh.ttc"
LATIN_FONT_PATH = r"C:\Windows\Fonts\segoeui.ttf"


def font(size: int, latin: bool = False):
    try:
        return ImageFont.truetype(LATIN_FONT_PATH if latin else FONT_PATH, size * S)
    except OSError:
        return ImageFont.load_default(size=size * S)


def canvas(title: str, subtitle: str):
    image = Image.new("RGB", (W * S, H * S), PAPER)
    draw = ImageDraw.Draw(image)
    draw.text((55 * S, 35 * S), title, font=font(34), fill=INK)
    draw.text((55 * S, 87 * S), subtitle, font=font(18), fill=MUTED)
    return image, draw


def ellipse(draw, box, fill, outline=INK, width=3):
    draw.ellipse(tuple(round(v * S) for v in box), fill=fill, outline=outline, width=width * S)


def line(draw, points, fill=INK, width=4):
    draw.line([(round(x * S), round(y * S)) for x, y in points], fill=fill, width=width * S, joint="curve")


def arc(draw, box, start, end, fill=INK, width=5):
    draw.arc(tuple(round(v * S) for v in box), start, end, fill=fill, width=width * S)


def footer(draw):
    line(draw, [(55, 1090), (845, 1090)], fill="#DAD2C7", width=1)
    draw.text((55 * S, 1110 * S), "PERSONAL FAN ART · PROCEDURAL CONCEPT · NOT OFFICIAL COLOR SPEC", font=font(13, True), fill=MUTED)
    draw.text((55 * S, 1140 * S), "Source of truth: character-spec.md · Proportions in Blender design units", font=font(13, True), fill=MUTED)


def draw_front(expression="neutral", full_body=True):
    image, draw = canvas("USAGI · FRONT", "Original fan-art proportion sketch / 正面比例草图 v1.0")
    # Ears behind the body and head.
    for box in [(338, 128, 424, 438), (476, 128, 562, 438)]:
        draw.rounded_rectangle(tuple(v * S for v in box), radius=42 * S, fill=YELLOW, outline=INK, width=3 * S)
    for box in [(357, 174, 405, 380), (495, 174, 543, 380)]:
        draw.rounded_rectangle(tuple(v * S for v in box), radius=24 * S, fill=PINK)
    ellipse(draw, (270, 584, 630, 1000), YELLOW)
    ellipse(draw, (230, 630, 322, 850), YELLOW_SHADOW)
    ellipse(draw, (578, 630, 670, 850), YELLOW_SHADOW)
    ellipse(draw, (281, 935, 430, 1035), YELLOW)
    ellipse(draw, (470, 935, 619, 1035), YELLOW)
    ellipse(draw, (160, 400, 740, 790), YELLOW)
    draw_face(draw, expression, center=450, eye_y=595, mouth_y=680)
    footer(draw)
    return image


def draw_face(draw, expression, center=450, eye_y=595, mouth_y=680):
    eye_dx = 117
    for side in [-1, 1]:
        line(draw, [(center + side * 188, eye_y + 8), (center + side * 199, eye_y + 27)], fill=PINK, width=4)
        line(draw, [(center + side * 209, eye_y + 4), (center + side * 220, eye_y + 23)], fill=PINK, width=4)
    if expression == "neutral":
        for side in [-1, 1]:
            line(draw, [(center + side * eye_dx - 17, eye_y - 53), (center + side * eye_dx + 17, eye_y - 56)], width=4)
    if expression in {"blink", "happy", "sleepy"}:
        for x in [center - eye_dx, center + eye_dx]:
            if expression == "happy":
                arc(draw, (x - 19, eye_y - 5, x + 19, eye_y + 30), 190, 350)
            else:
                arc(draw, (x - 18, eye_y + 1, x + 18, eye_y + 28), 180, 360, width=6)
    else:
        for x in [center - eye_dx, center + eye_dx]:
            scale = 1.28 if expression == "surprised" else 1.0
            ellipse(draw, (x - 13 * scale, eye_y - 27 * scale, x + 13 * scale, eye_y + 27 * scale), INK, outline=INK, width=1)
    if expression == "happy":
        ellipse(draw, (center - 40, mouth_y - 4, center + 40, mouth_y + 65), INK, outline=INK, width=2)
        ellipse(draw, (center - 23, mouth_y + 32, center + 23, mouth_y + 59), PINK, outline=PINK, width=1)
    elif expression == "surprised":
        ellipse(draw, (center - 31, mouth_y - 22, center + 31, mouth_y + 65), INK, outline=INK, width=2)
    elif expression in {"blink", "sleepy"}:
        line(draw, [(center - 31, mouth_y + 15), (center + 31, mouth_y + 15)], width=5)
    else:
        arc(draw, (center - 47, mouth_y - 16, center - 1, mouth_y + 31), 5, 145)
        arc(draw, (center + 1, mouth_y - 16, center + 47, mouth_y + 31), 35, 175)


def draw_side():
    image, draw = canvas("USAGI · SIDE", "Profile silhouette / 侧面轮廓与前后层级")
    draw.rounded_rectangle((382 * S, 128 * S, 468 * S, 448 * S), radius=42 * S, fill=YELLOW, outline=INK, width=3 * S)
    draw.rounded_rectangle((400 * S, 174 * S, 449 * S, 390 * S), radius=24 * S, fill=PINK)
    ellipse(draw, (312, 584, 585, 1000), YELLOW)
    ellipse(draw, (390, 935, 640, 1035), YELLOW)
    ellipse(draw, (290, 402, 626, 790), YELLOW)
    ellipse(draw, (490, 628, 585, 850), YELLOW_SHADOW)
    ellipse(draw, (527, 566, 559, 621), INK, outline=INK, width=1)
    arc(draw, (550, 639, 591, 690), 40, 160)
    line(draw, [(195, 120), (195, 1035)], fill="#CFC5B6", width=1)
    line(draw, [(183, 120), (207, 120)], fill=MUTED, width=1)
    line(draw, [(183, 1035), (207, 1035)], fill=MUTED, width=1)
    draw.text((75 * S, 540 * S), "3.20 BU", font=font(22, True), fill=MUTED)
    draw.text((90 * S, 575 * S), "总高（设计单位）", font=font(16), fill=MUTED)
    footer(draw)
    return image


def draw_back():
    image, draw = canvas("USAGI · BACK", "Rear silhouette / 背面及耳根结构")
    for box in [(338, 128, 424, 438), (476, 128, 562, 438)]:
        draw.rounded_rectangle(tuple(v * S for v in box), radius=42 * S, fill=YELLOW, outline=INK, width=3 * S)
    for box in [(357, 174, 405, 380), (495, 174, 543, 380)]:
        draw.rounded_rectangle(tuple(v * S for v in box), radius=24 * S, fill=PINK)
    ellipse(draw, (270, 584, 630, 1000), YELLOW)
    ellipse(draw, (230, 630, 322, 850), YELLOW_SHADOW)
    ellipse(draw, (578, 630, 670, 850), YELLOW_SHADOW)
    ellipse(draw, (281, 935, 430, 1035), YELLOW)
    ellipse(draw, (470, 935, 619, 1035), YELLOW)
    ellipse(draw, (160, 400, 740, 790), YELLOW)
    draw.text((55 * S, 1035 * S), "耳根位于 Head 骨骼；三段耳骨允许独立摆动。", font=font(18), fill=MUTED)
    footer(draw)
    return image


def save(image, path):
    image.resize((W, H), Image.Resampling.LANCZOS).save(path)


save(draw_front(), REFERENCE / "front.png")
save(draw_side(), REFERENCE / "side.png")
save(draw_back(), REFERENCE / "back.png")
for expression in ["blink", "happy", "surprised", "sleepy"]:
    save(draw_front(expression), EXPRESSIONS / f"{expression}.png")

print(f"Created reference sketches under {REFERENCE}")
