# Day 6 native regression — requested suites

Run at 2026-12-04 14:30 +08:00, node v22.18.0, Vite 200 at `http://127.0.0.1:1420`.
Serial execution; no source edits, commits, resets, or cleans. App processes after runs: 0.

| # | Suite | Exit | Passed / Total | Status |
|---|-------|------|----------------|--------|
| 1 | `native-ipc-e2e.mjs` | 0 | 35 / 35 | PASS |
| 2 | `native-webview-e2e.mjs` | 1 | 0 / 0 | BLOCKED (attach-only, no CDP 9333) |

## Requested results

- **native-ipc-e2e:** all 35 checks passed, including restart checks 8.1–8.5:
  restart, today total restored (2710000ms), rounds restored (2), one listener/new
  streamId, and a new round advancing 2000ms → 4000ms.
- **native-webview-e2e:** exited 1 after 120.5s without running a check. Exact error:
  `Error: WebView2 DevTools 端口 9333 不可用；请带 --remote-debugging-port 启动应用`.
  The suite attaches to an already-running app and never launches the exe itself;
  `native-ipc-e2e.mjs` stops its app in `finally`, so port 9333 was closed.

## Supplemental valid run (not one of the two requested commands)

Re-ran suite 2 once with the app pre-launched exactly as its header documents
(`--debug-port=9333`, temp data/profile dirs, `--force-scene=study`,
`--gpu-fallback`).

| Suite | Exit | Passed / Total | Status |
|-------|------|----------------|--------|
| `native-webview-e2e.mjs` (pre-launched app) | 1 | 7 / 8 | FAIL |

Exact failing assertion:

```text
AssertionError [ERR_ASSERTION]: 原生窗口内点击角色有反馈: "今天也一起学习吧！"
```

The bubble was `今天也一起学习吧！` before the CDP click and unchanged 400ms after.
Model loading, native WebView, 200×324 layout, brand/status, GLB/23 bones,
normalization, and buttons all passed. `runtimeErrors` was `[]`.

## Day 6 assessment

No restart-path regression found: checks 8.1–8.5 passed. Quit-time checkpoint,
single-instance mutex, and tray are not exercised by these two suites.
`tests/day6-native-e2e.mjs` covers them but was outside the requested command set
and was not run.

Logs: `native-ipc-e2e.log`, `native-webview-e2e.log`,
`native-webview-e2e.manual-launch.log`. Reports: `native-ipc-e2e.json`,
`native-webview-e2e.manual-launch.json`.
## 后续复跑（Day 6 修复后）

`native-webview-e2e.mjs` 在补齐 `@tap` 绑定并显式聚焦窗口后复跑为 **10/10 PASS**，
报告见同目录 `native-webview-e2e.final.json`。上面的 0/0 是“未预启动应用”的首次结果，
7/8 是预启动后的中间结果，均保留用于说明修复前的状态。

