"""Numeric verification of the screenshots produced by tests/avatar-e2e.mjs.

Checks the rendered character (silhouette, ears, eyes, mouth, animation and
mode differences) without needing to view the images.
Exit code 1 when a check fails.
"""
from __future__ import annotations

import json
import sys
from collections import deque
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
ARTIFACTS = HERE / "artifacts"
failures: list[str] = []
checks: list[dict] = []

# UI chrome occupies the top bar and the mood/HUD bars.
UI_TOP = 58
UI_BOTTOM = 600


def check(name, ok, detail=None):
    checks.append({"check": name, "ok": bool(ok), "detail": detail})
    if not ok:
        failures.append(f"{name}: {detail}")


def load(name):
    path = ARTIFACTS / name
    if not path.exists():
        failures.append(f"缺少截图 {name}")
        return None
    return Image.open(path).convert("RGB")


def is_cream(pixel):
    """Shaded #FFF0C3: retain blue=195, but reject white UI/bubbles."""
    r, g, b = pixel
    return r > 175 and g > 160 and 115 < b < 246 and r - b > 10 and g - b > 6 and 1 < r - g < 60


def is_pink(pixel):
    """Shaded #F5B7C7, shared by inner ears and cheek patches."""
    r, g, b = pixel
    return r > 165 and g > 100 and b > 115 and r - g > 22 and b - g > 5


def is_character_color(pixel):
    return is_cream(pixel) or is_pink(pixel)


def character_mask(image):
    """Character pixels inside the play area (excludes all UI chrome)."""
    pixels = image.load()
    width, height = image.size
    mask = set()
    for y in range(UI_TOP, UI_BOTTOM):
        for x in range(width):
            if is_character_color(pixels[x, y]):
                mask.add((x, y))
    return mask


def pink_mask(image):
    """Inner-ear and cheek pink only. Used as the per-ear structural marker."""
    pixels = image.load()
    width, height = image.size
    mask = set()
    for y in range(UI_TOP, UI_BOTTOM):
        for x in range(width):
            if is_pink(pixels[x, y]):
                mask.add((x, y))
    return mask


def bbox_of(mask):
    if not mask:
        return None
    xs = [point[0] for point in mask]
    ys = [point[1] for point in mask]
    return [min(xs), min(ys), max(xs), max(ys)]


def runs_in_row(mask, y):
    xs = sorted(point[0] for point in mask if point[1] == y)
    runs, start, previous = [], None, None
    for x in xs:
        if start is None:
            start = previous = x
            continue
        if x - previous > 2:
            runs.append((start, previous))
            start = x
        previous = x
    if start is not None:
        runs.append((start, previous))
    return [run for run in runs if run[1] - run[0] >= 4]


def dark_blobs(image, y0, y1, x0, x1, threshold=300, min_pixels=40):
    pixels = image.load()
    dark = {
        (x, y)
        for y in range(y0, y1)
        for x in range(x0, x1)
        if sum(pixels[x, y]) < threshold
    }
    seen, blobs = set(), []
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
        if len(members) >= min_pixels:
            xs = [m[0] for m in members]
            ys = [m[1] for m in members]
            blobs.append({
                "pixels": len(members),
                "centroid": (round(sum(xs) / len(xs)), round(sum(ys) / len(ys))),
                "bbox": [min(xs), min(ys), max(xs), max(ys)],
            })
    blobs.sort(key=lambda blob: -blob["pixels"])
    return blobs


def diff_ratio(a, b):
    if a is None or b is None or a.size != b.size:
        return 0.0
    pa, pb = a.load(), b.load()
    width, height = a.size
    changed = total = 0
    for y in range(UI_TOP, UI_BOTTOM, 2):
        for x in range(0, width, 2):
            total += 1
            if pa[x, y] != pb[x, y]:
                changed += 1
    return changed / total if total else 0.0


idle_a = load("idle-a.png")
idle_b = load("idle-b.png")
happy = load("happy.png")
sleepy = load("sleepy.png")
listening = load("listening.png")
vrm = load("vrm.png")

mask = character_mask(idle_a) if idle_a else set()
box = bbox_of(mask)
report: dict = {"artifacts": str(ARTIFACTS)}
check("角色出现在画面中", len(mask) > 5000, len(mask))

if box:
    width, height = idle_a.size
    box_width = box[2] - box[0] + 1
    box_height = box[3] - box[1] + 1
    report["silhouette"] = {
        "bbox": box,
        "size": [box_width, box_height],
        "widthHeightRatio": round(box_width / box_height, 3),
        "areaRatio": round(len(mask) / ((UI_BOTTOM - UI_TOP) * width), 4),
    }
    check("角色不会填满整窗（< 45%）", len(mask) < 0.45 * (UI_BOTTOM - UI_TOP) * width, len(mask))
    check(
        "角色水平居中（偏差 < 12% 宽度）",
        abs((box[0] + box[2]) / 2 - width / 2) < width * 0.12,
        box,
    )
    check("角色高度占 60%–95% 可视区", 0.6 * (UI_BOTTOM - UI_TOP) < box_height < 0.95 * (UI_BOTTOM - UI_TOP), box_height)
    # Reference geometry: fused head/body width 2.2, total height 3.2.
    check("宽圆融合身形（宽高比 0.62–0.78）", 0.62 < box_width / box_height < 0.78, round(box_width / box_height, 3))

    # Long, closely paired ears, not widely separated rabbit ears.
    #
    # Independence is a *structural* property, so measure it on the inner-ear
    # pink rather than on the outer cream silhouette. The cream belongs to the
    # fused body shell and the two ears lean into each other by design, so where
    # they visually meet is a function of the Idle phase: sampling rows 2%-18%
    # across three poses showed the cream fusing anywhere from 2% to 5% height.
    # Pinning the row at 3% therefore measured the animation phase, not the
    # geometry, and failed at random. The inner-ear meshes are per-ear and never
    # merge: at every sampled pose and every row in that band they resolve into
    # exactly two runs.
    pink = pink_mask(idle_a)
    ear_row = box[1] + max(4, int(box_height * 0.05))
    ear_runs = runs_in_row(pink, ear_row)
    report["ears"] = {
        "row": ear_row,
        "pinkRuns": ear_runs,
        "silhouetteRuns": runs_in_row(mask, ear_row),
    }
    check("顶部有两只独立内耳", len(ear_runs) == 2, ear_runs)
    if len(ear_runs) == 2:
        check("细耳并拢（总跨度 < 32% 头宽）", ear_runs[1][1] - ear_runs[0][0] < box_width * 0.32, ear_runs)

    def region(bounds, fractions):
        left, top, right, bottom = bounds
        w, h = right - left + 1, bottom - top + 1
        x0, y0, x1, y1 = fractions
        return [int(left + w * x0), int(top + h * y0), int(left + w * x1), int(top + h * y1)]

    def local_blobs(image, bounds, fractions, min_pixels=8):
        x0, y0, x1, y1 = region(bounds, fractions)
        return dark_blobs(image, y0, y1, x0, x1, min_pixels=min_pixels)

    # Eyes at x=±.33,z=1.60. Restrict each ROI independently: the big
    # brows (z=1.67..2.105) and cheek hatches must not count as eyes.
    eye_blobs = []
    for side, xa, xb in [("left", 0.27, 0.45), ("right", 0.56, 0.76)]:
        blobs = local_blobs(idle_a, box, (xa, 0.475, xb, 0.575), min_pixels=20)
        check(f"{side} 圆黑眼存在", len(blobs) == 1, blobs)
        if blobs:
            eye = blobs[0]
            eye_blobs.append(eye)
            ex0, ey0, ex1, ey1 = eye["bbox"]
            ew, eh = ex1 - ex0 + 1, ey1 - ey0 + 1
            check(f"{side} 眼睛近圆且尺寸合理", 0.65 < ew / eh < 1.45 and 0.035 < eh / box_height < 0.09, eye)
            glints = sum(
                1 for y in range(ey0, ey1 + 1) for x in range(ex0, ex1 + 1)
                if min(idle_a.getpixel((x, y))) > 180
                and max(idle_a.getpixel((x, y))) - min(idle_a.getpixel((x, y))) < 35
            )
            check(f"{side} 黑眼内有浅色高光", glints >= 2, glints)
    report["eyes"] = eye_blobs
    if len(eye_blobs) == 2:
        centers = sorted(blob["centroid"][0] for blob in eye_blobs)
        check("双眼居中且间距符合参考", abs(sum(centers) / 2 - (box[0] + box[2]) / 2) < box_width * 0.035 and 0.24 < (centers[1] - centers[0]) / box_width < 0.37, centers)

    report["brows"] = []
    report["cheeks"] = []
    for side, xa, xb in [("left", 0.14, 0.42), ("right", 0.58, 0.86)]:
        brows = local_blobs(idle_a, box, (xa, 0.33, xb, 0.54), min_pixels=20)
        # The camera's elevated perspective shifts the front-mounted face
        # below the simple z/height projection. Exclude the round eye tips
        # that can enter the bottom of this brow ROI, not the long arc.
        brows = [b for b in brows if b["bbox"][3] - b["bbox"][1] + 1 > box_height * 0.08]
        brow = brows[0] if brows else None
        report["brows"].append(brow)
        check(f"{side} 大弧眉", brow is not None and 0.08 < (brow["bbox"][3] - brow["bbox"][1] + 1) / box_height < 0.18 and (brow["bbox"][2] - brow["bbox"][0]) > box_width * 0.14, brow)

        # Cheeks at x=±.63,z=1.40: require pink AND four separate ink hatches.
        cheek_xa, cheek_xb = (0.10, 0.31) if side == "left" else (0.69, 0.90)
        cheek_roi = (cheek_xa, 0.56, cheek_xb, 0.66)
        cx0, cy0, cx1, cy1 = region(box, cheek_roi)
        pink_pixels = sum(is_pink(idle_a.getpixel((x, y))) for y in range(cy0, cy1) for x in range(cx0, cx1))
        hatches = local_blobs(idle_a, box, cheek_roi, min_pixels=3)
        cheek = {"pinkPixels": pink_pixels, "hatches": hatches}
        report["cheeks"].append(cheek)
        check(f"{side} 粉腮红及四条黑纹", pink_pixels > box_width * box_height * 0.004 and len(hatches) == 4, cheek)

    def mouth_shape(image):
        """Only the central 22% of face width; never count cheek hatches.

        Recompute bounds per frame to follow idle/happy body translation. A
        bbox-normalized binary signature compares shape, not animation offsets.
        """
        empty = {"pixels": 0, "height": 0, "width": 0, "relativeHeight": 0, "relativeWidth": 0}
        bounds = bbox_of(character_mask(image)) if image else None
        if bounds is None:
            return empty, set()
        # Mouth x=±.105,z=1.17..1.36, plus stroke/animation margin.
        roi = region(bounds, (0.40, 0.565, 0.62, 0.72))
        x0, y0, x1, y1 = roi
        dark = {(x, y) for y in range(y0, y1) for x in range(x0, x1) if sum(image.getpixel((x, y))) < 300}
        mouth_box = bbox_of(dark)
        if mouth_box is None:
            return empty, set()
        mx0, my0, mx1, my1 = mouth_box
        mw, mh = mx1 - mx0 + 1, my1 - my0 + 1
        binary = Image.new("1", (mw, mh))
        for x, y in dark:
            binary.putpixel((x - mx0, y - my0), 1)
        normalized = binary.resize((32, 32), Image.Resampling.NEAREST)
        signature = {(x, y) for y in range(32) for x in range(32) if normalized.getpixel((x, y))}
        return {"pixels": len(dark), "height": mh, "width": mw, "bbox": mouth_box, "roi": roi,
                "relativeHeight": round(mh / (bounds[3] - bounds[1] + 1), 4),
                "relativeWidth": round(mw / (bounds[2] - bounds[0] + 1), 4)}, signature

    resting, resting_signature = mouth_shape(idle_a)
    happy_mouth, happy_signature = mouth_shape(happy)
    union = resting_signature | happy_signature
    shape_difference = len(resting_signature ^ happy_signature) / len(union) if union else 0
    report["mouth"] = {"resting": resting, "happy": happy_mouth, "normalizedShapeDifference": round(shape_difference, 4)}
    for label, mouth in [("待机下垂 omega", resting), ("开心", happy_mouth)]:
        check(f"{label} 嘴部局部尺寸合理", mouth["pixels"] >= 12 and 0.025 < mouth["relativeHeight"] < 0.095 and 0.055 < mouth["relativeWidth"] < 0.15, mouth)
    # Neutral already has a hanging lower lip: happy need not be twice as tall.
    check("开心与待机嘴形真实不同（排除平移）", shape_difference > 0.12, report["mouth"])

idle_motion = diff_ratio(idle_a, idle_b)
report["diffs"] = {
    "idleMotion": round(idle_motion, 5),
    "happy": round(diff_ratio(idle_b, happy), 5),
    "sleepy": round(diff_ratio(happy, sleepy), 5),
    "listening": round(diff_ratio(sleepy, listening), 5),
    "vrm": round(diff_ratio(listening, vrm), 5),
}
check("待机动画持续产生变化", idle_motion > 0.001, round(idle_motion, 5))
check("点击后画面明显变化", report["diffs"]["happy"] > 0.01, report["diffs"]["happy"])
check("困倦模式画面不同", report["diffs"]["sleepy"] > 0.01, report["diffs"]["sleepy"])
check("倾听模式画面不同", report["diffs"]["listening"] > 0.01, report["diffs"]["listening"])
check("VRM 渲染画面可用", report["diffs"]["vrm"] > 0.002, report["diffs"]["vrm"])

report["checks"] = checks
report["failures"] = failures
report["passed"] = not failures
(ARTIFACTS / "runtime-verification.json").write_text(
    json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8"
)
print(json.dumps(report, ensure_ascii=False, indent=2))
sys.exit(0 if not failures else 1)
