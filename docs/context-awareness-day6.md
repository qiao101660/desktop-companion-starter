# Context Awareness — Day 6 桌面体验与生命周期

- 日期：2026-12-04
- 分支：`feature/context-awareness-v04`
- 起点 HEAD：`80562512cc15a058a4fcc7d5bbf2d2881528a62a`（Day 5 最终验收文档）
- Day 5 正式提交：`8585b84ea354c2581e83bc1d122fedb01fb502ba`、`1ee8f076d0f1ddf990b2a3cf3a55958138f8ac7d`、
  `3227525e0d38beedbea8e0cd27450e308da24cba`、`80562512cc15a058a4fcc7d5bbf2d2881528a62a`

## 0. 结论

Day 6 的三块工作全部完成：正常沙箱 WebView2 复核、窗口管理 + 系统托盘、生命周期与退出持久化。
本轮**没有修改** V2 Final GLB、23 根骨骼、蒙皮权重、材质、现有动画/交互控制器、`RestartGate` 语义或
SQLite 独立持久化队列；未接入 ASR、LLM、TTS，未进入 Day 7。

| 类别 | 结果 | 证据 |
|---|---|---|
| 正常沙箱 WebView2（Debug） | PASS | `stock-sandbox-page.json` / `stock-debug-page.png` |
| 正常沙箱 WebView2（Release） | PASS | `stock-sandbox-page.json` / `stock-release-page.png` |
| 窗口模式切换（200×324 ↔ 420×680） | PASS | `native-lifecycle-e2e.json` |
| 窗口隐藏 / 显示 / 置顶 / 位置持久化 | PASS | `native-lifecycle-e2e.json`、`window-state.json` |
| 整窗点击穿透（可逆） | PASS | `native-lifecycle-e2e.json` |
| 逐像素透明区域穿透 | NOT TESTED（未实现） | 见 §3.4 |
| 托盘菜单动作（显示/隐藏/暂停/学习/退出） | PASS（命令路径） | `native-lifecycle-e2e.json` |
| 真实鼠标点击托盘图标 | NOT TESTED | 见 §4.3 |
| 单实例保护 | PASS | `native-lifecycle-e2e.json` |
| 退出时 SQLite checkpoint + 重启恢复 | PASS | `native-lifecycle-e2e.json` |
| 崩溃前活动轮次恢复（≤5s 丢失） | PASS（Rust 集成测试） | `lifecycle_regression.rs` |
| Scheduler / ContextService 清理 | PASS | `cargo test`、`day6-behavior-stability.mjs` |
| 30 分钟行为模拟（MockClock） | PASS | `behavior-timeline-day6.json` |
| 30 分钟真实墙钟长跑 | NOT TESTED | 见 §8 |
| Debug / Release 原生窗口 | PASS | `stock-sandbox-page.json` |

## 1. 前置检查与约束

| 检查 | 结果 |
|---|---|
| 当前分支 | `feature/context-awareness-v04` |
| 起点 HEAD | `80562512cc15a058a4fcc7d5bbf2d2881528a62a` |
| Day 5 持久化修复已提交 | 是（`3227525` 学习轮次持久化；`8056251` 验收文档） |
| 工作区脏文件基线 | 143 项（20 未跟踪 + 123 修改；75 项仅换行符差异，48 项真实内容差异） |
| 处理方式 | 逐项记录，未执行 `git clean` / `reset --hard` / 批量格式化；只暂存 Day 6 明确文件 |

Day 6 开始前的只读盘点由 `tests/day6-preflight.mjs` 生成：

- `tests/artifacts/v04-day6/preflight-git-state.json`
- `tests/artifacts/v04-day6/preflight-git-state.txt`

工作区遗留的 143 项脏文件（资产校验 JSON、Rust CRLF、旧测试产物）保持原样，未混入本提交。

## 2. Day 6.1 — WebView2 正常沙箱复核

### 2.1 历史事实（Day 4.1，仍然成立）

2026-12-03 的会话里，正常沙箱启动后浏览器进程存活、**没有 renderer**、`/json/list` 的页面 `url` 为空；
Crashpad 有 `GPU process isn't usable. Goodbye.`；只有 `--no-sandbox` 能加载。这是真实的发布阻塞记录，
不是配置误读，详见 `docs/webview2-diagnostics.md`。

### 2.2 本轮复核结果

本轮在**不修改任何开关**的前提下重新测量，判定标准仍是**页面是否加载**，不是进程是否存活：

| 运行 | 沙箱 | `--no-sandbox` | 结果 |
|---|---|---|---|
| 5× 环境变量 CDP 启动 | 正常 | 否 | 页面加载，renderer 1，GPU 1 |
| 3× 应用 `--debug-port` 启动 | 正常 | 否 | 页面加载，renderer 1，GPU 1 |
| 3× 完全裸启动（无 CDP） | 正常 | 否 | 窗口可见，renderer 1，GPU 1，画面已绘制 |
| Debug 构建 | 正常 | 否 | `乌萨奇已就绪`，canvas 525×850 |
| Release 构建 | 正常 | 否 | `乌萨奇已就绪`，canvas 525×850 |

合计 **11/11** 次正常沙箱启动成功。Day 6 代码完成后又复测 Debug 与 Release 各一次，均为
`renderer=1`、`gpu=1`、`noSandbox=false`，见 `tests/artifacts/v04-day6/stock-sandbox-page.json`。

### 2.3 根因判断与残余风险

- WebView2 / Edge 运行时版本未变（`158.0.4370.45`），应用开关未变。
- 2026-12-01 有 NVIDIA `nvlddmkm` TDR（事件 4101）；2026-12-03 有 `msedgewebview2.exe` 访问冲突
  （`msedge.dll`，`0xc0000005`）；每次启动两个虚拟显示适配器的 `WUDFRd` 加载失败（Kernel-PnP 219）。
- 2026-12-03 22:15 关机、12-04 08:52 重启后不再复现。

因此结论是：**历史阻塞真实存在；重启后不再复现；根因未定位到代码缺陷，残留瞬时 GPU 栈故障风险。**
不能把本轮成功写成“沙箱问题已彻底修复”。默认配置仍是正常沙箱，`--gpu-fallback` 仍是显式诊断开关，
诊断模式的成功不计入生产通过。

另有一次裸启动在 `taskkill` 后立刻重开时报 `failed to create webview: 0x80004005`；干净间隔重试 3/3 成功。
该场景由本轮的单实例保护与启动隔离覆盖，不归因于沙箱策略。

## 3. 窗口管理

### 3.1 模式

| 模式 | 逻辑尺寸 | 用途 |
|---|---|---|
| `pet` | 200×324 | 默认宠物窗口，完整显示耳朵、头部和五官 |
| `study` | 420×680 | 打开学习抽屉时放大到设计尺寸 |

切换以**底部中心**为锚点：宽度左右对称扩展，高度向上增长，脚不离开任务栏，窗口位置再按当前显示器
工作区夹紧。纯函数 `anchored_origin` / `clamp_origin` 有单元测试（`window_state.rs`）。

前端只在抽屉开合时调用 `window_set_mode`，从不直接 `set_size`，因此持久化状态与真实窗口不会分叉。

### 3.2 拖动

继续复用现有 `UsagiInteraction` → `UsagiScene.beginWindowDrag()` → `start_dragging()` 链路，
没有新增第二套拖动实现。窗口 `Moved` 事件把物理坐标写入 `<data-dir>/window-state.json`，
拖动期间最多每 600ms 落盘一次，退出时强制落盘。

### 3.3 置顶

默认置顶（与既有行为一致），`alwaysOnTop` 持久化；无边框窗口仍不显示阴影。

### 3.4 点击穿透

本轮实现的是**整窗**点击穿透（`set_ignore_cursor_events(true)`）：开启后所有点击落到下方窗口，
托盘菜单“点击穿透”是恢复路径。该开关可逆、有自动化测试。

**逐像素透明区域穿透未实现**：需要 `SetWindowRgn` + 前端实时提供角色轮廓，且会裁剪渲染；
本轮不把它伪装成“已支持”，在验收表中记为 NOT TESTED。

### 3.5 位置持久化

`window-state.json` 与 `settings.json`、`study-history.sqlite3` 同目录，原子写入（临时文件 + rename）。
文件损坏或缺失时回退默认值，不影响启动；首次启动居中；恢复位置按当前显示器工作区夹紧。

## 4. 系统托盘

### 4.1 菜单

| 菜单项 | 行为 |
|---|---|
| 显示乌萨奇 | 显示、取消最小化、聚焦主窗口 |
| 隐藏到托盘 | 仅隐藏窗口；学习计时与采样继续 |
| 暂停 / 恢复主动陪伴 | 冻结自主动作与主动消息；学习计时不受影响；菜单文案与勾选同步 |
| 点击穿透 | 切换整窗穿透；勾选状态与实际一致 |
| 打开学习面板 | 显示窗口并通知前端展开抽屉（窗口切到 `study`） |
| 退出 | 真正的退出：停止采样、flush SQLite、退出事件循环 |

左键单击托盘图标等同“显示乌萨奇”；右键打开菜单。

“退出”路径单独复核过：通过 `debug_tray_invoke("tray.quit")` 走真实菜单处理函数，
进程以 0 退出，`tasklist` 残留 0；不是只关闭 WebView 窗口。

### 4.2 暂停语义

“暂停主动陪伴”不是暂停学习计时。前端 `BehaviorDirector.setCompanionPaused(true)` 暂停 Scheduler，
并在暂停期间**静默消费**学习完成/休息完成事件，恢复后不会补放历史庆祝或重复消息。

### 4.3 测试边界

真实通知区域的鼠标点击无法由 CDP 可靠合成，因此自动化走 `debug_tray_invoke`，调用与真实点击**完全相同**的
`tray::handle_menu`。真实托盘点击、真实鼠标悬停/右键菜单外观记为 NOT TESTED，需人工验收。

## 5. 生命周期管理

### 5.1 单实例

`CreateMutexW` 命名互斥量（`Local\UsagiDesktopCompanion-<identifier>`），在 Tauri Builder 之前获取。
第二次启动会 `FindWindowW("Desktop Companion")` + `ShowWindow` + `SetForegroundWindow`，然后以 0 退出。
不会创建第二个窗口、第二个采样器、第二个托盘图标或第二个 SQLite 写入者。

### 5.2 关闭与退出

- 点击窗口 `×`：`CloseRequested` 被拦截，窗口隐藏到托盘，学习计时继续。
- 托盘“退出”或系统结束会话：设置 `quitting`，执行唯一的 `shutdown_once()`：
  1. 停止并 join 采样线程（含 `LifecycleMonitor`）；
  2. 把 tracker 已产生但尚未确认的完成轮次写入 SQLite；
  3. `PRAGMA wal_checkpoint(TRUNCATE)` 并关闭连接；
  4. 持久化窗口位置；
  5. `app.exit(0)`。
- 退出路径幂等：`RunEvent::Exit` 再次调用不会重复停止/写库。

### 5.3 崩溃恢复

采样线程每 5 秒把进行中的轮次写入 `<data-dir>/active-round.json`（仅在 `running` 且已累计 ≥30 秒时）。
下次启动读取该文件，作为 `interrupted` 轮次写入历史（`completed_reason = "interrupted"`），
按 session id 去重，然后删除文件；超过 24 小时或不足 30 秒的检查点直接丢弃，避免把被杀掉的测试进程
变成虚假学习时间。

**边界**：只恢复已累计的有效学习时长，不重放 `RestartGate`、暂停原因或提醒状态；崩溃最多丢失 5 秒。

### 5.4 前端清理

`App.vue` 的清理收敛为幂等 `disposeAll()`，同时挂在 `onBeforeUnmount`、`pagehide`、`beforeunload`：
取消 `requestAnimationFrame`、`behavior.dispose()`（Scheduler 实例计数减一）、注销全部 Tauri 事件监听、
清掉气泡定时器。Scheduler 的 `start()` 本身幂等，重复挂载不会重复启动，也不会让动作频率翻倍。

### 5.5 修复的既有缺口

原生回归发现：点击角色时手势已经识别为 `tap Head`，但语音气泡从未更新——`onAvatarTap` 存在却未绑定。
本轮补上 `@tap="onAvatarTap"`，既恢复点击反馈，也让 `native-webview-e2e` 从 8 项扩到 10 项后仍全通过。

同时修正窗口启动顺序带来的焦点问题：为恢复位置先隐藏创建、后 `show()`，导致第一次点击被 Windows
用于激活窗口。现在 `show()` 之后显式 `set_focus()`。

## 6. 行为 / 情绪系统兼容

未改 BehaviorPolicy、BehaviorArbiter、EmotionController 的决策与优先级；只增加“托盘暂停”这一外部状态，
以及暂停期间的事件静默消费。验证结果：

- Sleep / WakeUp / OnBreak 连续 10 次固定种子运行一致；
- SkipBreak 后 `roundStarted` 能恢复调度；
- OnBreak → Running 恢复、BreakDue → OnBreak 暂停；
- 学习完成只庆祝一次、休息完成只唤醒一次；
- Happy 播放期间不会被 Idle 基础姿态覆盖，动作结束恢复正常；
- Sleep 状态下触摸耳朵有反应，动作结束后回到 Sleep；
- 页面重载不重放历史庆祝。

## 7. 自动化测试

### 7.1 Day 6 新增

| 套件 | 结果 | 覆盖 |
|---|---|---|
| `tests/day6-native-e2e.mjs` | PASS 9/9 | 窗口模式、隐藏/显示、托盘命令、点击穿透、拖动不误触、单实例、退出持久化与重启、进程清理 |
| `tests/day6-behavior-stability.mjs` | PASS 8/8 | 10× Sleep/WakeUp、SkipBreak、30 分钟模拟、Scheduler 生命周期、重挂载、历史不重放、暂停语义、睡眠中触摸 |
| `src-tauri/tests/lifecycle_regression.rs` | PASS 4/4 | 检查点恢复一次、短期/过期检查点丢弃、重复关闭安全、窗口状态读写 |
| `window_state.rs` 单元测试 | PASS 6/6 | 夹紧、锚点、尺寸、序列化、损坏回退 |
| `single_instance.rs` 单元测试 | PASS 1/1 | 第二次获取被拒、释放后可重新获取 |

证据文件：

- `tests/artifacts/v04-day6/native-lifecycle-e2e.json`
- `tests/artifacts/v04-day6/behavior-stability-day6.json`
- `tests/artifacts/v04-day6/behavior-timeline-day6.json`
- `tests/artifacts/v04-day6/stock-sandbox-page.json`
- `tests/artifacts/v04-day6/day6-pet-mode.png`
- `tests/artifacts/v04-day6/day6-study-mode.png`
- `tests/artifacts/v04-day6/day6-restart.png`
- `tests/artifacts/v04-day6/stock-debug-page.png`
- `tests/artifacts/v04-day6/stock-release-page.png`

### 7.2 回归（Day 1 – Day 5）

| 套件 | 结果 | 备注 |
|---|---|---|
| `cargo test`（全部 target） | PASS 196 | 174 单元 + 4 生命周期 + 14 持久化 + 4 白名单 |
| `native-ipc-e2e.mjs` | PASS 35/35 | 含重启后轮次恢复 |
| `native-webview-e2e.mjs` | PASS 10/10 | 原生窗口渲染与点击反馈 |
| `behavior-regression.mjs` | PASS 22/22 | |
| `day5-final-stability.mjs` | PASS 20/20 | |
| `avatar-e2e.mjs` | PASS 31/31 | |
| `interaction-e2e.mjs` | PASS 18/18 | |
| `animation-e2e.mjs` | PASS 24/24 | |
| `study-panel-e2e.mjs` | PASS 49/49 | |
| `live-ui-check.mjs` | PASS 13/13 | |
| `context-fullscreen-e2e.mjs` | PASS 24/24 | |
| `context-lifecycle-e2e.mjs` | PASS 26/26 | |
| `context-scene-e2e.mjs` | PASS 52/52 | 2 项环境跳过 |
| `context-timer-e2e.mjs` | PASS 79/79 | 1 项环境跳过 |
| `context-self-window-e2e.mjs` | PASS 25/26 + 1 ENV-BLOCKED | `fixture window was not foreground`，与 Day 5 相同的前台焦点限制，其余断言全通过 |
| `npm run build`（vue-tsc + vite） | PASS | 仅保留既有 chunk 体积提示 |

`native-webview-e2e.mjs` 的最终结果为 10/10：本轮第一次复跑时它在“点击角色有反馈”上失败（手势已识别为
`tap Head`，但气泡未更新），由此定位并修复了 `@tap` 未绑定；修复后连同新增的窗口检查一起全通过。
最终报告：`tests/artifacts/v04-day6/regression-native/native-webview-e2e.final.json`。

原始日志：

- `tests/artifacts/v04-day6/regression-frontend/`
- `tests/artifacts/v04-day6/regression-context/`
- `tests/artifacts/v04-day6/regression-native/`

## 8. NOT TESTED 与残余风险

| 项 | 原因 |
|---|---|
| 30 分钟真实墙钟长跑 | 用 MockClock 完整模拟 30 分钟；真实墙钟 30 分钟留给人工验收 |
| 真实鼠标点击托盘图标 | 通知区域无法由 CDP 合成；菜单处理函数已通过命令路径覆盖 |
| 逐像素透明区域点击穿透 | 未实现（整窗穿透已实现并测试） |
| 运行中拔插显示器 / 改 DPI | 只验证了重启后按当前工作区夹紧 |
| 真实锁屏 / 睡眠 / 独占全屏注入 | 继承 Day 5 的环境限制，行为层已有脚本覆盖 |
| NSIS 安装包安装/卸载 | 本轮未打包安装器 |
| WebView2 历史白屏根因 | 未定位；重启后 11/11 不复现，保留残余风险 |

## 9. 修改文件

产品源码：

- `desktop-companion/src-tauri/Cargo.toml`
- `desktop-companion/src-tauri/src/lib.rs`
- `desktop-companion/src-tauri/src/awareness_commands.rs`
- `desktop-companion/src-tauri/src/context/awareness.rs`
- `desktop-companion/src-tauri/src/context/history.rs`
- `desktop-companion/src-tauri/src/context/ipc.rs`
- `desktop-companion/src-tauri/src/context/tracker.rs`
- `desktop-companion/src-tauri/src/lifecycle.rs`（新增）
- `desktop-companion/src-tauri/src/single_instance.rs`（新增）
- `desktop-companion/src-tauri/src/tray.rs`（新增）
- `desktop-companion/src-tauri/src/window_runtime.rs`（新增）
- `desktop-companion/src-tauri/src/window_state.rs`（新增）
- `desktop-companion/src/App.vue`
- `desktop-companion/src/awareness/types.ts`
- `desktop-companion/src/behavior/director.ts`

测试与证据：

- `desktop-companion/src-tauri/tests/lifecycle_regression.rs`（新增）
- `desktop-companion/tests/day6-behavior-stability.mjs`（新增）
- `desktop-companion/tests/day6-native-e2e.mjs`（新增）
- `desktop-companion/tests/webview2-day6-stock-shot.mjs`（改为隔离数据目录）
- `desktop-companion/tests/artifacts/v04-day6/`（新增证据）

文档：

- `docs/context-awareness-day6.md`（本文件）
- `docs/webview2-diagnostics.md`（追加 Day 6 复核）

## 10. Git 提交

| 内容 | 提交 |
|---|---|
| Day 6 实现与测试 | `d3c4efaf2bc0c8952457347a0a812fd0b74109af` |
| Day 6 文档与证据 | 本提交 |

## 11. 停止点

Day 6 完成。所有自动化结果为 PASS，仅保留上表 NOT TESTED 项。停止开发，等待人工验收；
获得 Day 7 授权前不继续。
