# Desktop Companion 0.1.0 — Release Readiness

- 日期：2026-12-04
- 基线：`62d60d6`（Day 6 最终提交）
- Day 7 工作树：`codex/v04-day7-release`
- 结论：**可以进入人工验收 / RC 候选**；自动化范围内没有 FAIL，仍有明确的 NOT TESTED 项。

## 1. 发布包

| 项 | 值 |
|---|---|
| 安装包 | `Desktop Companion_0.1.0_x64-setup.exe` |
| 安装包大小 / SHA256 | 6,207,393 B / `9c4864cae46a83f72f44865b8ce2ebc0aed6fb009e8291860c58d6dda27148f4` |
| 主程序大小 / SHA256 | 14,637,056 B / `c967d96c5d7643d8838fffc3fcb2c0d1069c3c95703b1a06c3007d97517417fd` |
| 安装范围 | 当前用户；`%LOCALAPPDATA%\Desktop Companion` |
| 用户数据 | `%APPDATA%\com.personal.desktopcompanion` |
| WebView2 | Evergreen，依赖系统 Runtime（本机 `Edg/158.0.4370.45`） |
| 包内容 | 仅产品可执行文件与卸载器；验收探针由 Cargo feature 隔离 |

## 2. 验收矩阵摘要

| 领域 | 结果 |
|---|---|
| 真实桌面（模式、DPI、多屏、拖动、穿透、单实例、退出、位置恢复） | PASS（12/12） |
| 安装 / 覆盖安装 / 卸载 / 重装 / 数据保留 | PASS（11/11） |
| 学习生命周期（15+1 分钟快跑、SkipBreak、FinishRound、崩溃恢复） | PASS（6/6） |
| 45 分钟专注 + 5 分钟休息（真实墙钟） | PASS（4/4） |
| 真实 VS Code 前台分类 | PASS（6/6） |
| WebView2 正常沙箱 Debug + Release | PASS |
| 行为 / 情绪 / Scheduler（MockClock，Day 5 + Day 6 专项） | PASS |
| V0.3 – Day 6 全量回归 | PASS（683 项检查，0 FAIL，3 项环境 NOT TESTED） |

完整逐项结果见 `release-test-matrix.json` 与 `docs/context-awareness-day7.md`。

发布包实测：安装包 6,207,393 B；安装后主程序 14,637,056 B。正常沙箱下
50 分钟连续学习运行无白屏、无 renderer/GPU 退出。

## 3. 已知风险

| 风险 | 级别 | 说明 / 处置 |
|---|---|---|
| WebView2 正常沙箱历史白屏，根因未定位 | 中 | 本机当前 Runtime + 驱动组合下 Debug/Release/长跑均正常；保留残余风险，发布后首次冷启动需按 `docs/webview2-diagnostics.md` 复核 |
| 两个虚拟显示适配器（GameViewer、OrayIddDriver） | 中 | 事件日志持续报 `Kernel-PnP 219`；与历史 GPU 栈故障时间线重合，无法在本机排除 |
| 通知区域托盘图标未经真实鼠标点击 | 低 | 托盘菜单命令路径已由原生套件覆盖；发布前建议人工点一次 |
| 真实锁屏 / 睡眠 / 会话恢复未实测 | 低 | 行为层对注入事件已有覆盖；语义不变 |
| GPU 占用未采集 | 低 | 计数器无样本；CPU 0%、内存峰值已记录 |
| 逐像素穿透仅 Pet 模式抽样 | 低 | Release 安装版抽检通过；Study 模式未逐像素覆盖 |
| 开机自启动未实现 | 低 | 产品范围未包含，文档中明确 |

## 4. 回滚

- 代码回滚：`git checkout 62d60d6`（Day 6 基线）。
- 安装回滚：卸载当前版本后重新安装上一构建的 NSIS 包；用户数据位于
  `%APPDATA%\com.personal.desktopcompanion`，卸载不会删除，可原样保留。
- 沙箱回滚：不要用 `--no-sandbox` 作为默认；如遇白屏，先按
  `docs/webview2-diagnostics.md` 采集证据，必要时人工使用 `--gpu-fallback` 仅做诊断。

## 5. 发布前人工检查清单

- [ ] 在目标机器冷启动一次 Release，确认页面不是白屏。
- [ ] 鼠标点击托盘图标，确认菜单可操作。
- [ ] 锁屏 / 睡眠 / 唤醒各一次，确认角色暂停与恢复。
- [ ] 真实 45 分钟一轮学习，确认提醒与休息。
- [ ] 从安装包重新安装一次，确认用户数据仍在。
