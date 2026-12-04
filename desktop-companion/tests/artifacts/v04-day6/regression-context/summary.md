# Day 6 Context Regression

- Date: 2026-12-04
- Runtime: Node v22.18.0; Vite `http://127.0.0.1:1420` returned HTTP 200.
- Verdict: PASS with one known environment-blocked foreground-focus assertion; no new failures.

| Suite | Exit | Passed/Total | Skipped | Status | Failing tests |
| --- | ---: | ---: | ---: | --- | --- |
| `context-fullscreen-e2e.mjs` | 0 | 24/24 | 0 | PASS | None |
| `context-lifecycle-e2e.mjs` | 0 | 26/26 | 0 | PASS | None |
| `context-scene-e2e.mjs` | 0 | 52/52 | 2 | PASS | None |
| `context-timer-e2e.mjs` | 0 | 79/79 | 1 | PASS | None |
| `context-self-window-e2e.mjs` | 1 | 25/26 | 0 | ENVIRONMENT-BLOCKED | `2 实时前台采样命中构造器窗口本身` (`"fixture window was not foreground"`) |

## Skips

- Scene: `5 普通最大化不误判 / 多显示器 / 混合 DPI`; `8 此刻锁屏的实时验证`.
- Timer: `暂停原因 session_locked / system_suspended / fullscreen_dnd 的实时触发`.

The sole self-window failure is the known unattended-desktop foreground-focus limitation and matches the Day 5 baseline. All other assertions passed.
