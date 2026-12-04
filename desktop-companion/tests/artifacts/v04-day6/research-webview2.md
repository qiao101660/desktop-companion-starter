# Day 6 WebView2 stock-sandbox investigation

Captured: 2026-12-04 (Asia/Shanghai)
Scope: read-only product investigation; no source/config changes.

## Verdict

The stock sandbox now loads the application. It is **not** reproducible as a
current blocker:

| Run | Stock? | `--no-sandbox`? | Result |
|---|---|---|---|
| 5× env-CDP launches | yes | **no** | page loaded, renderer 1, GPU 1 |
| 3× app `--debug-port` launches | yes | **no** | page loaded, renderer 1, GPU 1 |
| 3× fully bare launches (no CDP) | yes | **no** | window visible, renderer 1, GPU 1, painted |
| Debug build, stock | yes | **no** | `乌萨奇已就绪`, canvas 525×850 |
| Release build, stock | yes | **no** | `乌萨奇已就绪`, canvas 525×850 |

11/11 stock launches succeeded after a full shutdown/reboot. Screenshots:

- `stock-debug-page.png`
- `stock-release-page.png`
- `stock-bare-1.png`
- `stock-bare-2.png`
- `stock-bare-3.png`

## Environment

| Item | Value |
|---|---|
| OS | Windows 11 家庭中文版 10.0.22631 |
| Last boot | 2026-12-04 08:52:08 +08:00 |
| WebView2 Runtime | 158.0.4370.45 (only version installed) |
| Edge | 158.0.4370.45 (same version) |
| Runtime folder mtime | 2026-11-27 |
| GPU | Intel Iris Xe 32.0.101.7085; NVIDIA RTX 3070 Ti Laptop 32.0.16.2114 |
| Virtual displays | GameViewer 15.6.5.199; OrayIddDriver 17.50.19.949 |
| Identity | non-elevated, session 1 |
| Defender | enabled, real-time on, ASR rule list unavailable |

## What the previous failure actually was

The Day 4.1 record is accurate for its session:

- stock sandbox: browser process alive, **no renderer**, page `url: ""`;
- 1 Crashpad dump containing
  `FATAL:content/browser/gpu/gpu_data_manager_impl_private.cc:404] GPU process isn't usable. Goodbye.`;
- `--disable-gpu-sandbox` and `--in-process-gpu` also failed;
- only `--no-sandbox` loaded.

Additional evidence found today:

- Windows Application log, 2026-12-03 20:45:38:
  `msedgewebview2.exe 158.0.4370.45`, faulting module `msedge.dll`,
  exception `0xc0000005` (access violation), fault offset `0xea7807f`.
- System log, 2026-12-01 15:45:22: `Display driver nvlddmkm stopped responding
  and has successfully recovered` (event 4101, TDR).
- Every boot logs `Kernel-PnP 219` for `ROOT\DISPLAY\0000` and
  `ROOT\DISPLAY\0001` (`WUDFRd` failed to load) — the two virtual display
  adapters.
- EdgeUpdate log, 2026-12-02 16:07: `Failed to install [0x80040828]` for the
  WebView2 Runtime, but the installed 158 runtime matches the installed Edge
  and works today.

The old failure was therefore a **GPU-process crash in the user-mode Chromium
stack**, not a renderer-sandbox policy rejection. That explains why
`--disable-gpu-sandbox` did not help: the GPU process still died. It also
explains why `--no-sandbox` "worked": that path tolerates the GPU failure and
continues with a renderer.

## What changed

No runtime, Edge, or driver version changed. The only relevant change is a
**full shutdown at 2026-12-03 22:15 and boot at 2026-12-04 08:52**. The
GPU/driver state was reset. This points to a transient machine GPU-stack fault,
not an application configuration defect.

## New failure mode worth fixing

One launch produced:

`failed to create webview: WebView2 error: WindowsError(0x80004005)`

It happened immediately after `taskkill` while a previous instance was still
exiting (`taskkill` returned access denied), i.e. two app launches competed for
the same WebView2 runtime/profile. Three controlled bare launches with a clean
1.2 s gap all succeeded. Day 6's single-instance guard is the correct fix; do
not attribute this to the sandbox.

## Recommendations

1. Keep the shipping default at stock sandbox. Do not auto-apply `--no-sandbox`.
2. Keep `--gpu-fallback` explicit; never treat diagnostic-mode success as
   stock-sandbox success.
3. Add single-instance protection before creating the WebView2 window; the one
   `0x80004005` observed was a duplicate-launch/profile-lock symptom.
4. Consider a startup watchdog (e.g. 8–10 s DOM/ready probe) that surfaces a
   visible diagnostic message. If it fires, report it; do not silently drop the
   sandbox.
5. Preserve the historical blocker record with the new evidence: it was real on
   2026-12-03, is not reproducible after the 2026-12-04 reboot, and has no
   identified code-level root cause. Residual risk remains on machines with
   unstable GPU drivers/virtual displays.

## Evidence

- `webview2-day6-probe.json` — 11-flag matrix
- `webview2-day6-repeat.json` — 5× env-CDP, 3× app-debug, 2× bare
- `webview2-day6-bare.json` — 3× fully bare launches
- `stock-sandbox-page.json` — Debug/Release painted page
- `env-probe.json`, `event-probe.json`, `display-events.json`, `session-events.json`
- `stock-*.png` — rendered windows
