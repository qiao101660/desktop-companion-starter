"""Native window acceptance checks.

1. Finds the live "Desktop Companion" window, restores it and checks geometry.
2. Captures the window rectangle from the screen for a human-viewable artifact.
3. Verifies the WebView screenshot (native-webview.png, produced by
   tests/native-webview-e2e.mjs) by alpha channel and silhouette.

Run after `npm run tauri -- dev` plus `node tests/native-webview-e2e.mjs`.
"""
from __future__ import annotations

import ctypes
import json
import sys
from ctypes import wintypes
from pathlib import Path

from PIL import Image

OUT = Path(__file__).resolve().parent / "artifacts"
OUT.mkdir(parents=True, exist_ok=True)
failures: list[str] = []
checks: list[dict] = []


def check(name, ok, detail=None):
    checks.append({"check": name, "ok": bool(ok), "detail": detail})
    if not ok:
        failures.append(f"{name}: {detail}")


class RECT(ctypes.Structure):
    _fields_ = [("left", wintypes.LONG), ("top", wintypes.LONG),
                ("right", wintypes.LONG), ("bottom", wintypes.LONG)]


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [
        ("biSize", wintypes.DWORD), ("biWidth", wintypes.LONG), ("biHeight", wintypes.LONG),
        ("biPlanes", wintypes.WORD), ("biBitCount", wintypes.WORD),
        ("biCompression", wintypes.DWORD), ("biSizeImage", wintypes.DWORD),
        ("biXPelsPerMeter", wintypes.LONG), ("biYPelsPerMeter", wintypes.LONG),
        ("biClrUsed", wintypes.DWORD), ("biClrImportant", wintypes.DWORD),
    ]


user32 = ctypes.windll.user32
gdi32 = ctypes.windll.gdi32
GWL_EXSTYLE = -20
WS_EX_TOPMOST = 0x00000008

hwnd = None
candidates = []


@ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
def enum_proc(handle, _lparam):
    global hwnd
    length = user32.GetWindowTextLengthW(handle)
    if length == 0:
        return True
    buffer = ctypes.create_unicode_buffer(length + 1)
    user32.GetWindowTextW(handle, buffer, length + 1)
    if buffer.value != "Desktop Companion":
        return True
    candidates.append(int(handle))
    if hwnd is None:
        hwnd = handle
    return True


user32.EnumWindows(enum_proc, 0)
check("找到 Desktop Companion 原生窗口", bool(hwnd), candidates)

report: dict = {"candidates": candidates}

if hwnd:
    user32.ShowWindow(hwnd, 9)  # SW_RESTORE
    user32.SetForegroundWindow(hwnd)
    ctypes.windll.kernel32.Sleep(1200)

    rect = RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(rect))
    width = rect.right - rect.left
    height = rect.bottom - rect.top
    ex_style = user32.GetWindowLongW(hwnd, GWL_EXSTYLE) & 0xFFFFFFFF
    report["window"] = {
        "hwnd": int(hwnd),
        "rect": [rect.left, rect.top, rect.right, rect.bottom],
        "size": [width, height],
        "topmost": bool(ex_style & WS_EX_TOPMOST),
        "visible": bool(user32.IsWindowVisible(hwnd)),
        "minimized": bool(user32.IsIconic(hwnd)),
    }
    # Fractional display scaling (e.g. 125%) can round one logical pixel.
    check("紧凑窗口尺寸约为 200x324", abs(width - 200) <= 1 and abs(height - 324) <= 1, [width, height])
    check("窗口可见且未最小化", not user32.IsIconic(hwnd) and bool(user32.IsWindowVisible(hwnd)), report["window"])
    check("窗口保持置顶", report["window"]["topmost"], hex(ex_style))

    screen_dc = user32.GetDC(0)
    memory_dc = gdi32.CreateCompatibleDC(screen_dc)
    bitmap = gdi32.CreateCompatibleBitmap(screen_dc, width, height)
    gdi32.SelectObject(memory_dc, bitmap)
    gdi32.BitBlt(memory_dc, 0, 0, width, height, screen_dc, rect.left, rect.top, 0x00CC0020 | 0x40000000)
    header = BITMAPINFOHEADER()
    header.biSize = ctypes.sizeof(BITMAPINFOHEADER)
    header.biWidth = width
    header.biHeight = -height
    header.biPlanes = 1
    header.biBitCount = 32
    buffer = ctypes.create_string_buffer(width * height * 4)
    gdi32.GetDIBits(memory_dc, bitmap, 0, height, buffer, ctypes.byref(header), 0)
    gdi32.DeleteObject(bitmap)
    gdi32.DeleteDC(memory_dc)
    user32.ReleaseDC(0, screen_dc)

    desktop_shot = OUT / "native-window.png"
    Image.frombuffer("RGB", (width, height), buffer, "raw", "BGRX", 0, 1).save(desktop_shot)
    report["desktopScreenshot"] = str(desktop_shot)

# ---------------------------------------------------- WebView content checks
webview_shot = OUT / "native-webview.png"
check("存在 WebView 截图（由 native-webview-e2e.mjs 生成）", webview_shot.exists(), str(webview_shot))

if webview_shot.exists():
    image = Image.open(webview_shot).convert("RGBA")
    width, height = image.size
    px = image.load()
    cream = pink = translucent = 0
    xs, ys = [], []
    for y in range(0, height, 2):
        for x in range(0, width, 2):
            r, g, b, a = px[x, y]
            if a > 24:
                translucent += 1
                # Ignore the pink logo and yellow mood chip. Native captures
                # can be DPI-scaled (e.g. 525x850 for a 420x680 CSS window).
                in_play_area = height * 58 / 680 <= y < height * 600 / 680
                # Match shaded #FFF0C3, not the obsolete saturated yellow.
                # Its base blue channel is 195, so b < 190 discards lit skin.
                is_cream = in_play_area and r > 175 and g > 160 and 115 < b < 246 and r - b > 10 and g - b > 6 and 1 < r - g < 60
                is_pink = in_play_area and r > 165 and g > 100 and b > 115 and r - g > 22 and b - g > 5
                cream += int(is_cream)
                pink += int(is_pink)
                if is_cream or is_pink:
                    xs.append(x)
                    ys.append(y)
    total = (width // 2) * (height // 2)
    box = [min(xs), min(ys), max(xs), max(ys)] if xs else None
    report["webview"] = {
        "size": [width, height],
        "creamRatio": round(cream / total, 4),
        "pinkRatio": round(pink / total, 4),
        "contentRatio": round(translucent / total, 4),
        "characterBox": box,
    }
    check("WebView 画面含透明区域", 0 < translucent / total < 0.6, report["webview"]["contentRatio"])
    check("WebView 渲染出奶油浅黄主体", cream / total > 0.02, report["webview"]["creamRatio"])
    check("WebView 可见粉色耳内/腮红", pink / total > 0.001, report["webview"]["pinkRatio"])
    if box:
        check("角色水平居中", abs((box[0] + box[2]) / 2 - width / 2) < width * 0.12, box)
        check("角色高度占 55%–95%", 0.55 < (box[3] - box[1]) / height < 0.95, box)
        ratio = (box[2] - box[0] + 1) / (box[3] - box[1] + 1)
        check("原生窗口保留宽圆身形比例", 0.62 < ratio < 0.78, round(ratio, 3))

report["checks"] = checks
report["failures"] = failures
report["passed"] = not failures
(OUT / "native-verification.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
print(json.dumps(report, ensure_ascii=False, indent=2))
sys.exit(0 if not failures else 1)
