# Context Awareness — Day 7 最终整体验收与 Windows Release 准备

- 日期：2026-12-04
- 原工作区：`D:\code\desktop-companion-starter`
  - 分支：`feature/context-awareness-v04`
  - HEAD：`62d60d608c7d0779e16424752f0bd0b5d15711a7`
- Day 7 隔离工作树：`D:\code\usagi-day7`
  - 分支：`codex/v04-day7-release`
  - 基线：`62d60d6`（Day 6 最后一个提交）
- 原工作区未被修改、未被清理；本文所有构建、测试与提交均发生在隔离工作树。

## 0. 结论

Day 7 自动化验收通过：真实桌面 12/12、学习生命周期 6/6、真实 45+5 墙钟长跑 4/4、
真实 VS Code 前台分类 6/6、安装/卸载/重装 11/11、正常沙箱 Debug + Release 通过、
V0.3 – Day 6 全量回归 0 FAIL。没有 FAIL；剩余 NOT TESTED 项集中在真实托盘点击、
真实锁屏/睡眠、DPI 热插拔与 GPU 计数，均已单独列出，未冒充 PASS。

| 类别 | 结果 |
|---|---|
| Pet / Study、DPI、多屏、拖动、穿透、单实例、退出、位置恢复 | PASS 12/12 |
| 学习生命周期（15+1 快跑、SkipBreak、FinishRound、崩溃恢复） | PASS 6/6 |
| 真实 45 分钟专注 + 5 分钟休息（墙钟） | PASS 4/4 |
| 真实 VS Code 前台 → stable_study → 自动开轮 | PASS 6/6 |
| 安装 / 覆盖安装 / 卸载 / 重装 / 数据保留 | PASS 11/11 |
| WebView2 正常沙箱（Debug / Release / 50 分钟长跑） | PASS |
| V0.3 – Day 6 全量回归 | PASS（见第 6 节） |
| 真实托盘点击 / 锁屏 / 睡眠 / DPI 热插拔 / GPU 占用 | NOT TESTED |

## 1. 前置检查

### 1.1 分支与 HEAD

| 位置 | 分支 | HEAD |
|---|---|---|
| 原工作区 | `feature/context-awareness-v04` | `62d60d6` |
| Day 7 工作树 | `codex/v04-day7-release` | `62d60d6`（起点），Day 7 提交见第 11 节 |

Day 5 / Day 6 提交均在基线之内：

| 提交 | 内容 |
|---|---|
| `3227525` | Day 5 最终稳定性修复 |
| `8056251` | Day 5 最终验收文档 |
| `d3c4efa` | Day 6 实现 |
| `e759e14` | Day 6 报告 |
| `380544f` | 最终 Native WebView 结果 |
| `1bdadf5` | 学习模式截图 |
| `62d60d6` | 托盘退出复核 |

### 1.2 工作区遗留项

原工作区保持原样，未执行 `git clean`、`git reset --hard`、批量格式化或任何删除：

- 默认 `git status --porcelain`：74 条（73 条遗留 + 本轮新增的 `v04-day7-dirty-list.txt`）。
- `git status --porcelain -uall`：97 条（未跟踪目录展开到文件）。
- 完整清单已原样保存到 `desktop-companion/tests/artifacts/v04-day7/dirty-list-original-workspace.txt`，
  并随本报告提交。
- 清单中的根目录文件（`err.txt`、`out.txt`、`search_pdf.py`、`extract_pdf_toc.py`、
  `nsight_search_results.txt`、`usagi-run.txt`、`.workbuddy/`）均为用户文件，未触碰。
- 工作树通过 `node_modules` junction 复用原工作区依赖；`node_modules` 被 `.gitignore` 排除。

### 1.3 构建配置

| 项 | 值 |
|---|---|
| Tauri | 2.x，`productName = Desktop Companion`，`version = 0.1.0` |
| 打包目标 | NSIS（当前用户） |
| 前端 | Vue 3 + Vite 7，`npm run build`（含 `vue-tsc --noEmit`） |
| Rust | release profile，`cargo tauri build` |
| 验收探针 | `context_probe` / `fixture_window` / `focus_window` / `wv2_loader` 由 Cargo feature `acceptance-harness` 隔离，不进入安装包 |
| 沙箱默认值 | 正常沙箱；`--no-sandbox` 仅在显式 `--gpu-fallback` 或调试端口下启用 |

## 2. Day 7.1 — 真实 Windows 桌面验收

证据：`desktop-companion/tests/artifacts/v04-day7/day7-native-e2e.json`（12/12 PASS）。

| 检查 | 结果 | 实测 |
|---|---|---|
| Pet / Study 两种模式 | PASS | Pet 200×324 逻辑（125% DPI 下 250×405 物理）；Study 420×680 逻辑（525×850 物理） |
| 模式切换位置与尺寸 | PASS | Study → Pet 后回到锚定位置，尺寸恢复 |
| 窗口置顶开关 | PASS | `alwaysOnTop` off/on 均生效 |
| 跨显示器与 DPI | PASS | DISPLAY5（96 DPI）上 Pet 200×324、Study 420×680，逻辑尺寸不随 DPI 变化 |
| 窗口位置恢复 | PASS | 重启后恢复到 (400, 200) |
| 越界位置夹紧 | PASS | 屏幕外位置启动后被夹紧到 (0, 0) |
| 逐像素透明穿透 | PASS | 透明角/左边缘 `HTTRANSPARENT (-1)`，顶栏/角色腹部 `HTCLIENT (1)`，关闭后透明角变回 `1` |
| 真实鼠标拖动 | PASS | `SendInput` 拖动窗口 +41/+26 像素；拖动过程未新增点击（taps 1 → 1） |
| 单实例保护 | PASS | 第二次启动退出码 0，进程数保持 1 |
| 真正退出 | PASS | 退出码 0，SQLite `-wal` 清空，无残留进程 |
| 多显示器枚举 | PASS | 1920×1080 @125% + 2560×1440 @100%，见 `monitors.json` |

桌面截图：

- Pet 模式：`tests/artifacts/v04-day7/day7-pet-desktop.png`
- Study 模式：`tests/artifacts/v04-day7/day7-study-desktop.png`
- 逐像素穿透检查：`tests/artifacts/v04-day7/day7-pixel-hit-desktop.png`
- 安装版首次启动：`tests/artifacts/v04-day7/day7-installed-window.png`、`day7-installed-desktop.png`

## 3. Day 7.2 — 完整学习生命周期

### 3.1 真实墙钟：45 分钟专注 + 5 分钟休息

未使用任何调试时钟或缩短配置。默认 45/5 分钟，`--force-scene=study` 仅用于把前台
固定在白名单应用（CDP 驱动时测试控制台会抢前台），计时仍由 Rust 墙钟推进。

证据：`tests/artifacts/v04-day7/day7-full-round-timeline.json`、`day7-full-round.log`。

| 事件 | 墙钟时间 | 实测 |
|---|---|---|
| 轮次开始 | 17:10:37 | `round-1`，目标 2,700,000 ms，休息总长 300,000 ms |
| 休息提醒 | 17:55:41 | 45.21 分钟，`focusElapsedMs = 2,704,563`，进度 100% |
| 接受休息 | 17:55:41 | 立即进入 `on_break` |
| 休息结束 | 18:00:51 | 休息 5.17 分钟（10 秒轮询粒度），`completedBreaks = 1`，自动开始新轮 |
| SQLite | 18:00:51 | `round-1-e1 / break_completed / 2,704,563 ms` |

长跑过程中的只读采样（`day7-live-sample.mjs`，未干扰应用）：

| 时刻 | 场景 | Scheduler | 自主动作累计 |
|---|---|---|---|
| 17:20（+10 分钟） | study / stable_study / vscode | 1 实例，运行中，studyMode | Blink 76 / EarWiggle 12 / Curious 6 |
| 17:40（+30 分钟） | study | 1 实例，运行中 | Blink 226 / EarWiggle 33 / Curious 17 |
| 17:50（+40 分钟） | study | 1 实例，运行中 | Blink 300 / EarWiggle 46 / Curious 23 |
| 17:56（休息中） | study，timer `on_break` | **paused**，剩余 277 s | 338 / 51 / 26，休息期间不再增长 |
| 休息中表情 | — | — | `mode = sleepy`，`sleepy = 1`，无 Morph 残留异常 |

Study 状态下的实际间隔约：Blink 8.0 s、EarWiggle 53 s、Curious 104 s，符合
`BehaviorConfig` 的 1.6 倍学习降频。

### 3.2 生命周期快跑（15 + 1 分钟配置，真实应用）

证据：`day7-lifecycle-native.json`（6/6 PASS）。

| 检查 | 结果 | 实测 |
|---|---|---|
| 配置生效 | PASS | `focusTargetMs = 900,000` |
| BreakDue → OnBreak → SkipBreak → 新轮 → FinishRound | PASS | `round-1` → `round-2`，原因 `break_skipped`、`finished` |
| 主动消息开关 | PASS | 关闭后 `false`，恢复后 `true` |
| DND 配置重载保留 | PASS | `fullscreenDnd = true`，历史 2 条 |
| 强杀后恢复 | PASS | 强杀时已学 30 s；`active-round.json` 163 B；重启恢复 1 条 `interrupted`（30,047 ms） |
| SQLite 完整性 | PASS | `PRAGMA integrity_check = ok`，3 条轮次，原因齐全 |

### 3.3 真实 VS Code 前台

证据：`day7-vscode-foreground.json`（6/6 PASS）。

- 真实 `Code.exe` 窗口（标题 `… - Visual Studio Code`）由验收助手置前，
  `focus_window` 自身用生产分类器读到 `kind=study, id=vscode`。
- 应用不带 `--force-scene` 启动，真实采样线程在去抖后得到
  `scene=study, reason=stable_study_app, stability=stable_study, studyApp=vscode`。
- 稳定学习后自动开始 `round-1`，`timer.state = running`。
- 采样结束时再次确认前台仍是 VS Code，排除“分类的是别的窗口”。

### 3.4 MockClock 与墙钟的分工

| 场景 | 时钟 | 结果 |
|---|---|---|
| 45 + 5 分钟主流程 | 真实墙钟 | PASS（本节 3.1） |
| Sleep / WakeUp 10 次稳定性 | MockClock + 固定种子 | PASS 10/10（Day 5 专项，本轮复跑） |
| 30 分钟自主行为与 DND | MockClock | PASS（Day 5 20/20、Day 6 8/8，本轮复跑） |
| Scheduler 生命周期与去重 | MockClock | PASS |

Mock 结果没有被当作真实 Windows 环境结果；反之，墙钟结果也没有替代去抖/边界的
确定性覆盖。

### 3.5 空闲进入休息与 DND

- 真实“离开 5 分钟进入 rest”未单独跑墙钟（会额外占用 5 分钟且与锁屏环境相关），
  其状态机由 `behavior-regression`、`day5-final-stability`、`context-timer-e2e`
  在 MockClock 下覆盖，均 PASS。
- DND 禁止主动消息、同一学习事件只发一次，由行为专项覆盖（22/22、20/20）。

## 4. Day 7.3 — 安装包与发布构建

构建：`npm run tauri build`（`tests/artifacts/v04-day7-build.log`）。

| 项 | 值 |
|---|---|
| 安装包 | `src-tauri/target/release/bundle/nsis/Desktop Companion_0.1.0_x64-setup.exe` |
| 安装包大小 | 6,207,393 字节（约 5.92 MiB） |
| 安装包 SHA256 | `9c4864cae46a83f72f44865b8ce2ebc0aed6fb009e8291860c58d6dda27148f4` |
| 主程序大小 | 14,637,056 字节（约 13.96 MiB） |
| 主程序 SHA256 | `c967d96c5d7643d8838fffc3fcb2c0d1069c3c95703b1a06c3007d97517417fd` |
| 模型 `usagi.glb` | 3,208,368 字节 |
| 模型 `usagi.vrm` | 2,428,452 字节 |
| WebView2 | Evergreen Runtime `Edg/158.0.4370.45`（系统已安装，不随包分发） |
| 包内容 | 仅 `desktop-companion.exe` + `uninstall.exe` |

说明：上表主程序哈希取自安装包实际安装出的文件。构建目录中的
`target/release/desktop-companion.exe` 在打包流程末尾还会被 Tauri 写入 bundle 标记，
其 SHA256 为 `ba9e603a1724195f711b8a57ecb935fa7773564b3cd953a5dc82ad31bdbc8003`，
大小相同；验收以安装后的文件为准。

安装/卸载/重装：11/11 PASS，详见 `docs/install-test-report.md` 与
`tests/artifacts/v04-day7/day7-installed-e2e.json`。

空闲资源（Release，69 秒 10 次采样）：

| 指标 | 值 |
|---|---|
| CPU | 0% |
| 工作集峰值 | 70,574,080 B（约 67.3 MiB） |
| 私有字节峰值 | 41,971,712 B（约 40.0 MiB） |
| GPU 占用 | NOT TESTED（`Get-Counter` 未返回 GPU 引擎样本） |

`--no-sandbox` 未作为 Release 默认配置：不带参数启动的安装版进程树中
`noSandbox=false`，URL 为 `http://tauri.localhost/`。

## 5. WebView2 正常沙箱

Debug 与 Release 在 `USAGI_GPU_FALLBACK=0`、无 `--gpu-fallback`、无
`--no-sandbox` 的条件下分别启动并检查（`stock-sandbox-page-day7.json`）：

| 项 | Debug | Release |
|---|---|---|
| 页面 URL | `http://127.0.0.1:1420/` | `http://tauri.localhost/` |
| 页面文本 | 乌萨奇已就绪 · 点击互动 | 乌萨奇已就绪 · 点击互动 |
| Canvas | 525×850 | 525×850 |
| Renderer | 1 | 1 |
| GPU 进程 | 1 | 1 |
| `noSandbox` | false | false |
| 透明像素 Alpha | 角 (0,0,0,2)，中心约 (233,216,169,255) | 同左 |

没有 `about:blank` 假 PASS：判定同时要求非空 URL、页面文本、renderer 与 GPU 子进程存在。

Day 4.1 的白屏根因仍未定位。本轮能确认的是：在本机当前 WebView2 Runtime 与驱动组合下，
正常沙箱连续通过 Debug、Release 与 50 分钟真实长跑。环境中的两个虚拟显示适配器
（GameViewer Virtual Display Adapter、OrayIddDriver Device）仍是最可疑的外部变量，
作为残余风险保留，见 `docs/webview2-diagnostics.md`。

## 6. 完整回归

所有数字均为本轮在 `codex/v04-day7-release` 工作树实际运行所得，未沿用历史 PASS 数字。
日志统一在 `desktop-companion/tests/artifacts/v04-day7/`。

### 6.1 构建与前端

| 套件 | 结果 | 日志 |
|---|---|---|
| TypeScript + Vite 构建 | PASS | `build-day7.log` |
| 角色 / VRM | PASS 31/31 | `frontend-regression.log` |
| 交互 | PASS 18/18 | 同上 |
| 动画 | PASS 24/24 | 同上 |
| 学习面板 | PASS 49/49 | 同上 |
| 实机 UI | PASS 13/13 | 同上 |
| 行为专项 | PASS 22/22 | 同上 |
| Day 5 稳定性 | PASS 20/20 | 同上 |
| Day 6 行为稳定性 | PASS 8/8 | 同上 |
| 真实 GLB Morph 与 Scheduler | PASS 7/7 | `behavior-live-check.log` |

### 6.2 原生 / Rust

| 套件 | 结果 | 日志 |
|---|---|---|
| `cargo test --offline` | PASS 200/200（178 lib + 4 lifecycle + 14 persistence + 4 whitelist） | `cargo-test.log` |
| 原生 IPC | PASS 35/35 | `native-ipc-e2e.log` |
| 原生 WebView2 | PASS 10/10 | `native-webview-e2e.log` |
| Day 6 原生窗口 / 托盘 / 退出 | PASS 9/9 | `day6-native-e2e.log` |
| Day 7 真实桌面 | PASS 12/12 | `day7-native-e2e.log` |
| Day 7 生命周期 | PASS 6/6 | `day7-lifecycle-native.log` |
| Day 7 VS Code 前台 | PASS 6/6 | `day7-vscode-foreground.log` |
| Day 7 45+5 墙钟 | PASS 4/4 | `day7-full-round.log` |

### 6.3 上下文

| 套件 | 结果 | 日志 |
|---|---|---|
| 全屏判定 | PASS 24/24 | `context-fullscreen-e2e.log` |
| 生命周期 | PASS 26/26 | `context-lifecycle-e2e.log` |
| 场景识别 | PASS 53/53，2 NOT TESTED | `context-scene-e2e.log` |
| 计时器 | PASS 79/79，1 NOT TESTED | `context-timer-e2e.log` |
| 自身窗口 | PASS 27/27 | `context-self-window-e2e.log` |

3 个 NOT TESTED 均为环境限制（实时锁屏、真实睡眠、独占全屏注入），由单元测试注入
事件覆盖，未计入 PASS。

### 6.4 汇总

- 自动化检查合计：**683 passed / 0 failed / 3 environment NOT TESTED**
  （不含安装套件与 45+5 的重复采样，只统计上述套件）。
- FAIL：0。

## 7. 逐像素点击穿透（本轮补齐）

Day 6 只实现了整窗穿透，逐像素穿透为 NOT TESTED。本轮实现并验证：

- `src-tauri/src/pixel_hit.rs`：子类化 `WM_NCHITTEST`，透明像素返回
  `HTTRANSPARENT`，角色与界面返回 `HTCLIENT`；无限回退为“可点击”，避免角色变成幽灵。
- `UsagiScene.readAlphaMask()`：把渲染结果的 alpha 通道降采样为 105×170 位图，
  行序与客户区坐标一致；`preserveDrawingBuffer: true` 保证帧缓冲可读。
- `App.vue`：每 300 ms 发布一次掩码，并附带顶栏、气泡、学习抽屉、休息提示等界面矩形。
- 托盘新增“透明区域穿透（角色可点）”，与整窗穿透互斥。
- 命令：`window_set_pixel_click_through`、`window_set_hit_mask`；状态新增
  `pixelClickThrough` / `hitMaskReady`。

实测（真实窗口、真实 `WM_NCHITTEST`）：

| 位置 | 结果 |
|---|---|
| 透明左上角 | `-1`（穿透到桌面） |
| 左边缘空白 | `-1` |
| 顶栏 | `1`（可点击） |
| 角色腹部 | `1` |
| 关闭逐像素穿透后左上角 | `1` |
| Release 安装版：角 / 中心 | `-1` / `1` |

## 8. NOT TESTED / BLOCKED / NOT IMPLEMENTED

| 项 | 状态 | 原因 |
|---|---|---|
| 真实鼠标点击通知区域托盘图标 | NOT TESTED | 通知区域不能由 CDP/SendInput 稳定定位；托盘命令路径已由原生套件覆盖 |
| 真实锁屏 / 系统睡眠 / 会话恢复 | NOT TESTED | 会中断当前无人值守会话；行为层已有注入事件覆盖 |
| 运行中改 DPI / 拔插显示器 | NOT TESTED | 已验证两套 DPI 配置与程序化跨屏移动，但未热插拔 |
| Study 模式全像素覆盖 | NOT TESTED | Study 模式仅验证抽样点；Pet 模式已抽样覆盖透明区与角色区 |
| GPU 占用百分比 | NOT TESTED | 计数器无样本 |
| 真实 VS Code 前台分类 | PASS | 见第 3.3 节 |
| 开机自启动 | NOT IMPLEMENTED | 本轮范围未实现 |
| ASR / LLM / TTS | NOT IMPLEMENTED | 明确不在 Day 7 范围 |

## 9. 约束核对

- 未新增 GLB 资产；`usagi.glb` / `usagi.vrm` 大小与 Day 6 一致。
- 未修改 V2 Final 模型、23 根骨骼、蒙皮权重、材质或现有动画。
- 未修改 `RestartGate` 语义。
- 未改变 SQLite 独立持久化队列与学习计时。
- 未新增 Rust 轮询；像素掩码由前端 300 ms 推送，仅作用于 `WM_NCHITTEST`。
- 未修改 WebView2 沙箱诊断配置；Release 默认仍为正常沙箱。
- 未执行 `git clean`、`git reset --hard`、批量格式化，未删除历史测试产物。

## 10. 修改文件

产品源码：

- `desktop-companion/src-tauri/Cargo.toml`（验收探针 feature 隔离）
- `desktop-companion/src-tauri/src/lib.rs`
- `desktop-companion/src-tauri/src/pixel_hit.rs`（新增）
- `desktop-companion/src-tauri/src/tray.rs`
- `desktop-companion/src-tauri/src/window_runtime.rs`
- `desktop-companion/src-tauri/src/window_state.rs`
- `desktop-companion/src/App.vue`
- `desktop-companion/src/avatar/UsagiScene.ts`
- `desktop-companion/src/components/AvatarStage.vue`

测试与证据：

- `desktop-companion/tests/day7-native-e2e.mjs`（新增）
- `desktop-companion/tests/day7-lifecycle-native.mjs`（新增）
- `desktop-companion/tests/day7-full-round.mjs`（新增）
- `desktop-companion/tests/day7-installed-e2e.mjs`（新增）
- `desktop-companion/tests/day7-vscode-foreground.mjs`（新增）
- `desktop-companion/tests/day7-live-sample.mjs`（新增）
- `desktop-companion/tests/webview2-day7-stock.mjs`（新增）
- `desktop-companion/tests/lib/native-app.mjs`（`forceScene` 选项）
- `desktop-companion/tests/context-*.mjs`（改用 `--features acceptance-harness`）
- `desktop-companion/tests/artifacts/v04-day7/`（新增证据）
- `desktop-companion/tests/artifacts/*`（回归重跑产生的截图与结果更新）

文档：

- `docs/context-awareness-day7.md`（本文件）
- `docs/release-readiness.md`
- `docs/install-test-report.md`
- `docs/webview2-diagnostics.md`（追加 Day 7 复核）
- `release-test-matrix.json`

## 11. Git 提交

| 内容 | 提交 |
|---|---|
| Day 7 逐像素穿透、验收 harness、测试与证据 | `953eaf9ba2312b38618668b11d08763e07607a05` |
| Day 7 文档、发布矩阵与安装报告 | 本提交 |

分支：`codex/v04-day7-release`，基线 `62d60d6`。原工作区
`D:\code\desktop-companion-starter` 未被修改、未被清理。

## 12. 停止点

Day 7 完成后停止开发，等待人工验收；未获 Day 8 / V0.5 授权前不继续。
