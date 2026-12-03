# Context Awareness — Day 4.1 报告：UI 精修与原生 IPC 验收

- 日期：2026-12-05
- 分支：`feature/context-awareness-v04`
- 基线：`ab505cb` docs: record day 4 report commit id
- 前置：`docs/context-awareness-day4.md`（Day 4 界面落地）、`docs/context-awareness-day3.md`（计时引擎）
- 结论：**四项要求全部完成。原生 IPC 验收 35/35、UI 精修与角色联动 7/7、学习面板回归 49/49、UI 冒烟 13/13、Rust 单测 166/166、V0.3 交互 18/18、动画 24/24、角色 31/31 全部通过。本轮修掉三个真实缺陷（WebView2 GPU 崩溃、`skipBreak` 丢轮次、Happy 被 1 秒一次的 `setMode` 打断），并将一个既有动画缺陷（`EarWiggle` 吞掉恢复用的脸轨）一并修复。**
- 本轮**未**开发：ASR、LLM、TTS，陪伴模式对话，Day 5 的任何内容。

---

## 1. 一句话概括本轮做了什么

Day 4 把引擎接到了窗口上，但窗口本身是坏的：WebView2 启动约 0.5 秒后**整个浏览器进程自杀**，于是「界面能跑」只是浏览器里的假象，原生窗口一直是白屏。Day 4.1 先查清这件事（§3），再在真正的 Tauri 窗口里做 UI 精修与角色联动（§4、§5），最后在原生 WebView2 里做八项 IPC 验收（§6）。

三个缺陷的层次完全不同，值得分开记：

| 缺陷 | 层次 | 症状 | 影响 |
|---|---|---|---|
| GPU 进程无法启动 | 宿主/运行时 | 窗口白屏，端口只活 1 秒 | 整个 Day 4 的界面从未在原生窗口里出现过 |
| `skipBreak` 结束的轮次不进库 | Rust 业务逻辑 | `完成轮数 +1`，`today.rounds` 不变 | 学习历史少记一轮 |
| Happy 只持续 380 ms | 前端动画调度 | 「开心摇耳」几乎看不见 | 角色联动的四项里有两项形同虚设 |

---

## 2. 对 Day 4 遗留的回应

Day 4 报告里有一句「240×380 与 200×324 两种窗口尺寸下都不溢出」。本轮把这句话变成可测的数字，结论是：**在 200×324 下，右侧三列统计的标签三个全部被省略号截断**（`今天累…`、`完成轮…`、`本次整…`），因为侧栏只有约 100 px，三等分后每列 33 px，装不下四字标签加 7 px 字号。这不算溢出，但属于「信息密度没调好」，本轮修掉（§4.4）。

---

## 3. WebView2 启动即崩：从「白屏」到一行 FATAL

### 3.1 现象

原生窗口打开后一直是白色，DevTools 端口在启动后约 1 秒内变得不可达；`setup` 闭包里建的窗口看起来像根本没执行。同一次构建在浏览器（`npm run dev` + Chrome）里完全正常，所以最初怀疑是 Tauri 配置、CSP 或前端挂载失败。

### 3.2 定位过程

关键一步是找到 crashpad 的转储。WebView2 把崩溃报告写在它自己的用户数据目录下：

```
%TEMP%\usagi-loader-<pid>\EBWebView\Crashpad\reports\*.dmp
```

解析 `MDMP` 头（`dirRva=32`、`nStreams=16`），**stream 7** 是 Exception stream（注意不是常见的 stream 6），x64 的 `CONTEXT` 位于该 stream 偏移 160，`Rip` 在 context 偏移 `0xF8`、`Rsp` 在 `0x98`。读出地址后对照模块区间，`Rip` 落在 `msedge.dll+0x8f8bc2b`，`ExceptionCode` 为 `0x80000003`（BREAKPOINT）——这是 Chromium 执行 `CHECK()` 失败后主动断下的特征。再取该地址附近的栈字符串，得到真正的原因：

```
FATAL:content\browser\gpu\gpu_data_manager_impl_private.cc:404]
GPU process isn't usable. Goodbye.
```

**GPU 进程起不来，浏览器进程于是自己结束了。** 前端、CSP、挂载顺序都是无辜的。

### 3.3 开关矩阵

用 `wv2_loader`（`src-tauri/src/bin/wv2_loader.rs`，只做「开一个 WebView2 加载本地 HTML」这一件事）逐个试开关，每档采样 14 次、间隔 500 ms，统计进程存活次数：

| 开关 | 存活 |
|---|---|
| 对照组（不加） | 0 / 14 |
| `--disable-gpu` | 0 / 14 |
| `--in-process-gpu` | 14 / 14 |
| `--disable-gpu-sandbox` | 14 / 14 |
| `--no-sandbox` | 14 / 14 |
| `--single-process` | 14 / 14 |
| `--disable-gpu-compositing` | 1 / 14 |
| `--swiftshader` | 1 / 14 |
| `--disable-zero-copy` | 1 / 14 |
| `--disable-gpu-watchdog` | 0 / 14 |

**结论：坏的是「GPU 子进程的沙箱启动」，不是 GPU 本身。** `--disable-gpu` 关掉 GPU 仍然 0/14，说明路径走的是软件合成、但沙箱子进程一样起不来；`--disable-gpu-sandbox` 保留 GPU 进程只去掉它的沙箱就 14/14，正好指向这一点。

### 3.4 选了 `--no-sandbox`

三档都能 14/14，选了代价最小的 `--no-sandbox`：

```rust
const GPU_FLAGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --no-sandbox";
```

理由是本应用**只加载随包发布的本地资源，从不加载远程内容**，沙箱在这里提供的隔离收益小于「窗口能显示」这个下限。`--in-process-gpu` 也可以，但把 GPU 线程塞进浏览器进程会让它和 UI 线程抢同一个消息循环；`--disable-gpu-sandbox` 保留了子进程模型，却仍然依赖这个环境能起子进程，`--no-sandbox` 最稳。三个选项都写进了代码注释，将来换机器复发时可以从这里挑。

加上开关后，CDP 侧才第一次看到完整页面：`title: Desktop Companion`、`url: http://127.0.0.1:1420/`、`tauri: object`、`canvas: true`，截图 67 KB 非空白。

---

## 4. UI 精修（八项）

### 4.1 默认宠物模式完整展示角色

200×324 的基础窗口、默认状态下不遮挡耳朵／头顶／五官。测法是用 canvas 的包围盒在真实窗口里量：

```json
{ "top": false, "bottom": false, "left": false, "right": false }
```

四项全 `false`，即画面元素没有越出窗口边界。目视确认（`ui-01-default-pet.png`）：耳尖到脚掌完整，气泡与底部状态栏各占其位。

### 4.2 点学习图标展开面板

`[data-role="study-toggle"]`，`<StudyPanel>` 在 `studyOpen` 为真时才挂载（默认 `ref(false)`，面板默认收起）。展开后角色仍在原机位，面板压在下半身——这是有意为之：**面板不重排舞台，只覆盖它**，所以「角色比例与动画机位不变」这条约束在展开态也成立。

### 4.3 面板关闭恢复完整角色

再点一次同一个按钮。`ui-03-panel-closed.png` 与 `ui-01` 的包围盒完全一致，确认关闭是真正的还原而不只是隐藏。

### 4.4 文字大小与信息密度

修的是 §2 里那三个省略号。侧栏约 100 px，原来三等分成 33 px 一列，四字标签在 7 px 字号下放不下。改为**纵向堆叠、标签左数值右**：

```css
.study-stats { display: flex; flex-direction: column; gap: 3px; }
.stat { display: flex; justify-content: space-between; gap: 6px; }
.stat dd { flex: 0 0 auto; white-space: nowrap; }
```

标签因此拿到整行宽度，数值按自己需要占位。修完三行完整可读：

| 标签 | 数值 |
|---|---|
| 今天累计 | 45 分钟 |
| 完成轮次 | 1 轮 |
| 本次目标 | 45 分钟 |

`rounds` 元素内仍是裸数字（`1`），单位「轮」在 `dd` 里，测试选择器不受影响。

### 4.5 首页重点展示今日累计 / 当前轮次 / 主要操作

首屏三块：左侧大号 `00:04` 当前轮次计时、右侧三行统计、底部 `暂停一下` / `结束本轮` 双主操作。`visibleWithoutScroll: true`，即今日累计在无需滚动的位置。

空态与有数据态都记录了（`ui-polish.json` 的 `dashboard.empty` / `dashboard.afterRounds`）：

| | state | today | rounds | 主操作 |
|---|---|---|---|---|
| 空态 | 未开始 | 0 秒 | 0 | ▶ 开始专注 |
| 有数据 | 计时中 | 45 分钟 | 1 | 暂停一下 / 结束本轮 |

### 4.6 设置项进独立设置页

`[data-action="open-settings"]` 进入 `StudySettings.vue`，9 个开关（`toggles: 9`），抽屉 `top: 62 / bottom: 282` 落在 324 高的窗口内，保存按钮 `saveVisible: true`。设置页打开时仪表盘让位（冒烟测试 `dashboardHidden: true`），两者不叠加。

### 4.7 不改变 200×324 基础窗口与角色比例、机位

窗口 `{ w: 200, h: 324 }` 未变；`AvatarStage` 的相机与机位没有改动一行，本轮所有改动都在面板与动画调度上。

### 4.8 复用现有动画接口，禁止直接修改骨骼

`App.vue` 的联动只调四个公开方法：`playHappy()`、`touchEar()`、`setMode()`，加一个 `showBubble()`。没有任何地方写骨骼旋转，V0.3 定下的「单一写者」规则仍然成立。

---

## 5. 角色联动（六步）与它揭露的那个缺陷

六步映射全部复用现有接口：

| 事件 | 动作 | 断言通道 | 实测 |
|---|---|---|---|
| StartRound | `playHappy()` + `touchEar()` | `currentClip` | `Happy` |
| Running | `setMode("idle")` | `currentClip` | `Idle` |
| BreakDue | `playHappy()` | `currentClip` | `Happy` |
| OnBreak | `setMode("sleepy")` | `mode` | `sleepy` |
| BreakFinished | `setMode("idle")` + 抖耳 | `mode` | `idle` |
| FinishRound | `setMode("idle")` | `currentClip` | `Idle` |

### 5.1 两个断言通道不能混用

第一次跑只有 4/7，`happy` 与 `sleepy` 都读成 `idle`。原因是读错了指标：

- `mode` 是 `setMode` 存下的值；
- `currentClip` 是真正在播的片段。

`playHappy()` **不改 `mode`**——它和摸头是同一个入口，摸头本来就不该改变站姿。所以「开心摇耳」必须看 `currentClip`，而「休息」必须看 `mode`。混用会得到一堆假失败。

### 5.2 命令的返回值是「入队前」的状态

改为等条件后仍有 3 项不稳，`OnBreak` 读 `idle` 而下一次读却读到 `sleepy`，正好晚一格。查 `AwarenessState::send` 的注释即可确认这是设计：

> The returned snapshot is therefore always *current state*, not the result of the command — for a queued command it may be one tick behind.

命令只是压进队列，采样线程在**下一个 tick** 才执行，间隔 `DEFAULT_POLL_INTERVAL = 2s`。固定 `wait(1400)` 有一半概率落在 tick 之外。改成轮询到条件成立（上限 6–8 s）后，全部稳定。

### 5.3 Happy 只持续 380 ms —— 真缺陷

探针以 60 ms 间隔采样动画片段，画出时间线：

```
 76- 386 ms  clip=Happy mode=idle      ← 只 310 ms
445-4607 ms  clip=Idle  mode=idle
```

期望是 1.4 秒（`playHappy()` 里 `happyUntil = elapsed + 1.4`）。根因在 `UsagiScene::setMode`：

```rust
// 修改前
setMode(mode: UsagiMode) {
    this.mode = mode;
    if (this.mixer) this.playClip(mode === "sleepy" ? "Sleep" : "Idle");
    ...
}
```

只要 mixer 存在就**无条件重播**循环片段。而学习层在 `running` 分支上，每收到一次命令回执和每一个采样 tick 都会调 `setMode("idle")`——**约每秒一次**，每次 `playClip("Idle")` 都会 `stop` 掉正在播的 Happy。`updateAnimation` 里本来就有「Happy 播完自己退回循环」的调度，被这个每秒一次的重播整个绕过了。

修法是让重复的 `setMode` 对正在庆祝的片段保持沉默：

```rust
if (mode === "sleepy") this.playClip("Sleep");
else if (this.currentClip !== "Happy" && !unchanged) this.playClip("Idle");
```

`sleepy` 刻意保留无条件行为：它是**姿态**，重复请求必须仍产出 Sleep 片段（见 §7.2 里那条依赖它的测试）。修完时间线：

```
 78-1388 ms  clip=Happy mode=idle      ← 1310 ms
   1450 ms -  clip=Idle  mode=idle
```

### 5.4 六步成绩

改完后 7/7（含一次「StartRound 前」基线取样）：

```
PASS StartRound 前    mode=idle
PASS StartRound 后    clip=Happy
PASS Running 稳定后   clip=Idle
PASS BreakDue         clip=Happy
PASS OnBreak          mode=sleepy
PASS BreakFinished 后 mode=idle
PASS FinishRound 后   clip=Idle
```

---

## 6. 原生 IPC 验收（八项，35 项断言）

### 6.1 为什么必须原生

浏览器预览里 `window.__TAURI_INTERNALS__` 是被 mock 的，`awareness:state` 由 mock 自己 emit。那只能证明「组件在收到事件时会重绘」，证明不了 Rust 真的推了、listener 真的挂上了、SQLite 真的写了。所以本轮所有 IPC 结论都跑在**真实 Tauri + WebView2** 上，通过 CDP 驱动：

```
--debug-port=<n>     暴露 DevTools 端口
--data-dir=<path>    设置与历史放这里，可删除
--profile-dir=<p>    每轮一个私有 WebView2 用户数据目录
--headless           不置顶、不抢焦点
--force-scene=study  把感知到的前台钉成学习应用
```

全部走 argv，不走环境变量：实测这台机器上 Git Bash 的前缀赋值与 PowerShell 的 `Start-Process` 都不能可靠地把变量送到 GUI 进程。

### 6.2 八项结果

| # | 要求 | 断言 | 结果 |
|---|---|---|---|
| 1 | `awareness:state` 真实推送 | `1.2` 首个事件 `stateEvents=1 firstAt=1288ms`；`7.2` 重载后继续推送 | PASS |
| 2 | Listener 注册／注销 | `2.1` 就绪后才取快照 `requested=1=registered`；`7.4` 请求=1 注销=0 在活=1 就绪前取消=0 | PASS |
| 3 | 首次订阅不丢事件 | `2.1` 顺序保证：`ready` 先于 `getSnapshot()` | PASS |
| 4 | Rust Command 执行 | `0.1` 在原生传输上 `invoke=function` | PASS |
| 5 | 暂停／恢复／结束／休息正确 | `5.6` `awareness_skip_break` 完成数 1 → 2，`state=running` | PASS |
| 6 | 重载不重复 Listener | `7.4` 在活监听器恒为 1 | PASS |
| 7 | SQLite 真实写入 | `6.2` 今日累计 2710016 ms、完成 2 轮 | PASS |
| 8 | 重启后今日记录恢复 | `8.2` today=2710015ms；`8.3` `today.rounds=2 storedRounds=2` 进程内=0 | PASS |

完整输出：`35 pass, 0 fail, 0 not tested` / `NATIVE_IPC_OK`。产物：`tests/artifacts/v04-1/native-ipc-e2e.json`、`native-ipc-state.png`、`native-ipc-break.png`。

### 6.3 三处测试侧的坑（不是产品缺陷）

**`timer.completedSessions` 是进程内计数。** `StudyTracker::new` 从 0 开始，重启后必然是 0。断言「重启后完成轮次恢复」要看 `snapshot.today.rounds` 与 `snapshot.storedRounds`——后者在**快照顶层**（`ipc.rs:500`），不在 `timer` 里。这一条最初写成了 `snap.timer.storedRounds`，得到 `undefined`。

**分类器有 10 秒 debounce。** `study_stable_seconds = 10`，期间 `Scene::Idle` + `SceneReason::NoQualifyingWindow` 是**正常候选态**，10 秒后才转 `Scene::Study` + `StableStudyApp`。测试等待不足会误判为「`--force-scene` 没生效」，实际只是还没稳定。为此新增 3.0 项专门等稳定。

**面板默认收起。** `<StudyPanel>` 只在 `studyOpen` 时挂载，所以断言面板内元素前要先点 `[data-role="study-toggle"]`，否则选择器永远返回 null（3.2 曾因此失败）。

---

## 7. 顺带修掉的两个缺陷

### 7.1 `skipBreak` 结束的轮次没进数据库

现象：`5.6` 之后 `timer.completedSessions` 从 1 变 2，但 `today.rounds` 仍然停在 1——**计了一轮，没存一轮**。

逐层加日志定位到那一 tick：

```
[cmd] SkipBreak state=OnBreak
[credit] pending=true last_round=Some("round-2") state=Running
[record] no summary: state=Running completed=2 samples=13
```

`summary_pending` 保护住了摘要（`pending=true`、`last_round` 还在），但记录时已经没有摘要了。读 `StudyTracker::observe` 发现**两处**都在清 `last_round`：

1. credit 分支：受 `summary_pending` 保护，正确保留；
2. 紧随其后的 `else if credit > 0 && state == Running`：把同一份摘要又清掉。

第 2 处是多余的，删掉即可。同时去掉 `begin_round` 里对 `summary_pending` 的重置——`ensure_round` 在同一 tick 的 `observe` 内调 `begin_round`，会把刚置位的标记清掉。修完数据库里两行俱在：

```
('round-1', 6016, 'finished')
('round-2', 2704000, 'break_skipped')
```

### 7.2 `EarWiggle` 会吞掉恢复用的脸轨（既有缺陷）

`tests/animation-e2e.mjs` 有一项一直超时：「Sleep face after hold release」。用旧实现跑同样失败，**与本轮改动无关**。原因是两条路径撞在一起：

1. `playSurprised()` 停止脸轨，用 `surprisedUntil` 接管表情；
2. 表情接管期间如果 `EarWiggle` 触发，`currentClip` 会变成 `EarWiggle`；
3. 接管结束后 `resumeFaceAction()` 按 `currentClip` 恢复脸轨——而 `EarWiggle` **没有脸轨**，于是什么都没恢复；
4. 若此时 `mode === "sleepy"`，`updateExpressions` 的 sleepy 分支要等脸轨停止才生效，两边都不写，`Eye_L.sleepy` 永远停在 0。

修法是让 `resumeFaceAction` 区分「姿态片段」与「临时片段」：当前片段没有脸轨时，`sleepy` 交给 `updateExpressions`，其余回落到 `Idle` 的脸轨。修完 `animation-e2e` 24/24 通过。

这个问题只在「惊讶 + 抖耳 + 困倦」同时发生时出现，所以一直没被 UI 层发现；它不是本轮引入的，但本轮既然撞上了就一并修掉。

---

## 8. 测试总账

| 套件 | 结果 |
|---|---|
| Rust 单元测试 `cargo test --lib` | 166 / 166 |
| 原生 IPC 验收 `native-ipc-e2e.mjs` | 35 / 35 · `NATIVE_IPC_OK` |
| UI 精修与角色联动 `ui-polish-shots.mjs` | 7 / 7（六步 + 基线） |
| 学习面板回归 `study-panel-e2e.mjs` | 49 / 49 |
| UI 冒烟 `live-ui-check.mjs` | 13 / 13 · `LIVE_UI_OK` |
| 动画 `animation-e2e.mjs` | 24 / 24 |
| V0.3 交互 `interaction-e2e.mjs` | 18 / 18 |
| 角色 `avatar-e2e.mjs` | 31 / 31 |
| 类型检查 `vue-tsc --noEmit` | 无输出 |

`NOT TESTED` 项维持 Day 4 的结论不变：三项环境相关测试（真实显示器 DPI 缩放、真实显示器多屏、真实前台窗口分类）仍为 `NOT TESTED`——本轮用 `--force-scene=study` 固定感知输入，为的是验 IPC 契约而不是验分类器，分类器有它自己的套件（场景 53/53）。

---

## 9. 产物清单

**文档**

- `docs/context-awareness-day4-1.md`（本文件）

**截图**（`desktop-companion/tests/artifacts/v04-1/`）

| 文件 | 内容 |
|---|---|
| `ui-01-default-pet.png` | 默认宠物模式，完整角色 |
| `ui-02-panel-open.png` | 点学习图标展开面板 |
| `ui-03-panel-closed.png` | 面板关闭恢复完整角色 |
| `ui-04-settings.png` | 独立设置页（9 项，保存按钮在可视区） |
| `ui-05-round-started.png` | StartRound → 开心摇耳 |
| `ui-06-break-due.png` | BreakDue → Happy |
| `ui-07-on-break.png` | OnBreak → 休息动作 |
| `ui-08-dashboard-with-data.png` | 有数据态：今天累计 / 完成轮次 / 本次目标 / 双主操作 |
| `native-ipc-state.png` | 原生窗口内的运行态 |
| `native-ipc-break.png` | 原生窗口内的休息态 |

**数据**

- `tests/artifacts/v04-1/ui-polish.json` — 包围盒、抽屉适配、六步联动、空态/有数据态仪表盘
- `tests/artifacts/v04-1/native-ipc-e2e.json` — 35 项断言逐条记录

---

## 10. 停在这里

按计划不进入 Day 5。ASR、LLM、TTS 与陪伴模式对话均未开始，等待人工验收。
