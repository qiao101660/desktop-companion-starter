"""Capture the live desktop-companion window straight from the OS compositor.

This exists because the acceptance evidence for the native Tauri window must be
grabbed from a *running, healthy* instance. Launching the exe from an AI session
injects a sandbox shim (tsbx.dll) into msedgewebview2.exe and the browser process
dies on a Chromium CHECK() before it ever paints, so a fresh screenshot can only
come from a window the user started themselves.

Usage:
    python tests/capture-native-window.py [--out artifacts/native-window.png]

It prints a JSON summary (hwnd / rect / pid / capture method / pixels) so the
caller can assert on more than "a file exists".
"""

from __future__ import annotations

import argparse
import ctypes
import ctypes.wintypes as wt
import json
import os
import struct
import sys

user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)


def enable_per_monitor_dpi() -> bool:
    """Become per-monitor DPI aware before touching any window geometry.

    Without this, GetWindowRect and GetWindowDC are silently virtualised on a
    scaled display: a 300x486 window reports 200x324 and PrintWindow hands back
    only the top-left crop, which reads as "the character's feet are missing".
    """
    try:
        # DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 == -4
        if user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4)):
            return True
    except AttributeError:
        pass
    try:
        # Fallback for pre-1803 (PROCESS_PER_MONITOR_DPI_AWARE == 2)
        return ctypes.WinDLL("shcore").SetProcessDpiAwareness(2) == 0
    except Exception:
        pass
    try:
        return bool(user32.SetProcessDPIAware())
    except Exception:
        return False


DPI_AWARE = enable_per_monitor_dpi()

PW_RENDERFULLCONTENT = 0x00000002
DIB_RGB_COLORS = 0
BI_RGB = 0


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [
        ("biSize", wt.DWORD),
        ("biWidth", wt.LONG),
        ("biHeight", wt.LONG),
        ("biPlanes", wt.WORD),
        ("biBitCount", wt.WORD),
        ("biCompression", wt.DWORD),
        ("biSizeImage", wt.DWORD),
        ("biXPelsPerMeter", wt.LONG),
        ("biYPelsPerMeter", wt.LONG),
        ("biClrUsed", wt.DWORD),
        ("biClrImportant", wt.DWORD),
    ]


class BITMAPINFO(ctypes.Structure):
    _fields_ = [("bmiHeader", BITMAPINFOHEADER), ("bmiColors", wt.DWORD * 3)]


def find_windows_by_title(title: str) -> list[tuple[int, int]]:
    """Return (hwnd, pid) for every visible top-level window with this title."""
    found: list[tuple[int, int]] = []
    proto = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)

    def callback(hwnd, _lparam):
        if not user32.IsWindowVisible(hwnd):
            return True
        length = user32.GetWindowTextLengthW(hwnd)
        if length <= 0:
            return True
        buf = ctypes.create_unicode_buffer(length + 1)
        user32.GetWindowTextW(hwnd, buf, length + 1)
        if buf.value == title:
            pid = wt.DWORD()
            user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
            found.append((hwnd, pid.value))
        return True

    user32.EnumWindows(proto(callback), 0)
    return found


def capture(hwnd: int) -> tuple[bytes, int, int, str]:
    rect = wt.RECT()
    if not user32.GetWindowRect(hwnd, ctypes.byref(rect)):
        raise OSError(f"GetWindowRect failed: {ctypes.get_last_error()}")
    width = rect.right - rect.left
    height = rect.bottom - rect.top
    if width <= 0 or height <= 0:
        raise OSError(f"window has no area ({width}x{height})")

    window_dc = user32.GetWindowDC(hwnd)
    if not window_dc:
        raise OSError("GetWindowDC failed")
    mem_dc = gdi32.CreateCompatibleDC(window_dc)
    bitmap = gdi32.CreateCompatibleBitmap(window_dc, width, height)
    previous = gdi32.SelectObject(mem_dc, bitmap)

    method = "PrintWindow(PW_RENDERFULLCONTENT)"
    ok = user32.PrintWindow(hwnd, mem_dc, PW_RENDERFULLCONTENT)
    if not ok:
        # Fall back to a straight blit of the window region. This keeps whatever
        # the desktop already composited, which is what the user actually sees.
        method = "BitBlt(window DC)"
        gdi32.BitBlt(mem_dc, 0, 0, width, height, window_dc, 0, 0, 0x00CC0020)

    info = BITMAPINFO()
    info.bmiHeader.biSize = ctypes.sizeof(BITMAPINFOHEADER)
    info.bmiHeader.biWidth = width
    # Negative height asks for a top-down scanline order, matching PNG layout.
    info.bmiHeader.biHeight = -height
    info.bmiHeader.biPlanes = 1
    info.bmiHeader.biBitCount = 32
    info.bmiHeader.biCompression = BI_RGB
    buffer = ctypes.create_string_buffer(width * height * 4)
    scanned = gdi32.GetDIBits(mem_dc, bitmap, 0, height, buffer, ctypes.byref(info), DIB_RGB_COLORS)

    gdi32.SelectObject(mem_dc, previous)
    gdi32.DeleteObject(bitmap)
    gdi32.DeleteDC(mem_dc)
    user32.ReleaseDC(hwnd, window_dc)

    if scanned == 0:
        raise OSError("GetDIBits returned no scanlines")
    return buffer.raw, width, height, method


def write_png(path: str, raw: bytes, width: int, height: int) -> dict:
    from PIL import Image

    # GetDIBits gives BGRA; PIL wants RGBA. Swap the two colour bytes in place.
    swapped = bytearray(raw)
    swapped[0::4], swapped[2::4] = raw[2::4], raw[0::4]
    image = Image.frombytes("RGBA", (width, height), bytes(swapped))

    # The window is layered + transparent. Fully transparent pixels arrive as
    # (0,0,0,0); report them separately so a black capture is not mistaken for
    # a rendered-but-dark character.
    alpha = image.getchannel("A")
    histogram = alpha.histogram()
    opaque = sum(histogram[16:])
    partial = sum(histogram[1:16])
    luminance = image.convert("L")
    non_black = sum(1 for value in luminance.getdata() if value > 8)

    os.makedirs(os.path.dirname(os.path.abspath(path)) or ".", exist_ok=True)
    image.save(path)
    return {
        "path": os.path.abspath(path),
        "bytes": os.path.getsize(path),
        "opaquePixels": opaque,
        "partialPixels": partial,
        "opaqueRatio": round(opaque / (width * height), 4),
        "nonBlackRatio": round(non_black / (width * height), 4),
    }


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--title", default="Desktop Companion")
    parser.add_argument("--pid", type=int, default=0, help="restrict to a process id")
    parser.add_argument(
        "--out",
        default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "artifacts", "native-window.png"),
    )
    args = parser.parse_args()

    candidates = find_windows_by_title(args.title)
    if args.pid:
        candidates = [item for item in candidates if item[1] == args.pid]
    if not candidates:
        print(json.dumps({"ok": False, "error": f"no visible window titled {args.title!r}"}, ensure_ascii=False))
        return 1

    hwnd, pid = candidates[0]
    try:
        raw, width, height, method = capture(hwnd)
    except OSError as error:
        print(json.dumps({"ok": False, "error": str(error)}, ensure_ascii=False))
        return 1

    stats = write_png(args.out, raw, width, height)
    print(
        json.dumps(
            {
                "ok": True,
                "hwnd": hwnd,
                "pid": pid,
                "title": args.title,
                "capture": method,
                "width": width,
                "height": height,
                "candidates": len(candidates),
                **stats,
            },
            ensure_ascii=False,
        )
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
