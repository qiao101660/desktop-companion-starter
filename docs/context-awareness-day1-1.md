# Context Awareness — Day 1.1 边界验收报告

- 日期：2026-12-03
- 分支：`feature/context-awareness-v04`
- 代码提交：`0787360` feat(context): fullscreen geometry proof and self-window grace
- 测试修正：`b847695` test(context): label the greeting assertion by what it measures
- 前置：`docs/context-awareness-day1.md`（`42dfc61` + `b053a4d`）
- 结论：**Day 1 遗留的两个"未验证假设"已全部转为实测：全屏判定 24/24、自身窗口 27/27、四款真实学习软件前台识别 4/4 实测命中。Day 1 里标 `NOT TESTED` 的三款前台路径本轮全部转 PASS。**
- 本轮**未**新增学习计时与场景状态机，未提前执行 Day 2，未接入 ASR / LLM / TTS，未改动 Usagi GLB、骨骼、材质、动画。

---

## 1. 测试环境（实测，非假设）

| 项 | 值 |
|---|---|
| 系统 | Windows（`win32`），真实桌面会话 |
| 显示器 1 | `1920×1080` @ `(0,0)`，主屏，**125%（120 DPI）**，工作区高 `1020`（任务栏 60px） |
| 显示器 2 | `2560×1440` @ `(1920,0)`，副屏，**100%（96 DPI）**，工作区高 `1392`（任务栏 48px） |
| DPI 感知模式 | `per-monitor-v2`（探针与构造器均为 `SetProcessDpiAwarenessContext` 显式设置） |

两台显示器**分辨率不同、缩放不同、工作区高度不同**。这一点是本节最重要的前提：用例 ⑤（DPI 缩放）与用例 ⑥（多显示器）因此是**真实环境验证**，不是模拟出来的。上一轮担心的"全屏判定没有真实全屏窗口可测"也因此不存在了。

---

## 2. 任务一：全屏识别验证

### 2.1 判定依据

全屏判定收敛为一个显式的类型 `WindowGeometry`，把判定用到的**每一个输入**都暴露出来，这样测试既能断言结论，也能断言依据：

```rust
pub struct WindowGeometry {
    pub hwnd: win32::HWND,
    pub frame: win32::Rect,      // GetWindowRect + DwmGetWindowAttribute 阴影
    pub monitor: win32::Rect,    // MonitorFromWindow + GetMonitorInfoW → rcMonitor
    pub work_area: win32::Rect,  // rcWork，仅供诊断
    pub zoomed: bool,            // IsZoomed
    pub minimized: bool,         // IsIconic
    pub fullscreen: bool,
}
```

| 依据 | 用途 |
|---|---|
| `IsZoomed` | **独立于矩形比对**排除最大化。最大化窗口算上 DWM 阴影后确实覆盖显示器，只看矩形必然误判 |
| `IsIconic` | 排除最小化。最小化窗口矩形在 `(-31992, -32000)`、尺寸 `183×34`，若只看矩形会被当成"小窗口"以外的怪值 |
| `GetWindowRect` / `DwmGetWindowAttribute` | 取得窗口实际覆盖范围 |
| `MonitorFromWindow` | 定位窗口所属显示器（多显示器时不能假设主屏） |
| `GetMonitorInfoW` 的 `rcMonitor` | 显示器**完整**矩形，判定只与它比 |
| `GetMonitorInfoW` 的 `rcWork` | **只写入诊断字段，从不参与比较** |
| 进程 DPI 感知 | 未感知时 `rcMonitor` 会落在另一套坐标系，见 §2.4 |

最终规则一行：

```rust
let fullscreen = !zoomed && !minimized
    && covers_within(frame, info.rc_monitor, FULLSCREEN_TOLERANCE_PX); // 4px
```

### 2.2 为什么不能用工作区矩形——双向反证

这不是偏好问题，是可以量化的错误。`WindowGeometry::fullscreen_if_work_area()` 保留在代码里**唯一的目的**就是让错误规则被实测打出来：

| 窗口 | `frame` | `rcMonitor` | `rcWork` | 正确判定（用 `rcMonitor`） | 错误规则（用 `rcWork`） |
|---|---|---|---|---|---|
| 普通最大化 | `1920×1080`* | `1920×1080` | `1920×1020` | 非全屏（`IsZoomed`） | **误判为全屏** ❌ |
| 无边框全屏 | `1920×1080` | `1920×1080` | `1920×1020` | **全屏** | **漏判为非全屏** ❌ |

\* 最大化窗口的 `frame` 与 `rcWork` 高度一致（1020），两者在"最大化"这件事上互相印证。

两个方向同时出错：**工作区矩形会把最大化误判成全屏，也会把真全屏漏判**。无论往哪边调容差都救不回来，因为这不是容差问题，是比较对象错误。套件里对应两条断言：

```
PASS  2 若改用工作区矩形则会误判（证明必须用显示器矩形）
PASS  3 若改用工作区矩形则会漏判（证明必须用显示器矩形）
```

### 2.3 测试矩阵（7 个用例，24 项断言，全绿）

| # | 用例 | 实测关键数据 | 结果 |
|---|---|---|---|
| 1 | 普通窗口 `800×600 @ (80,80)` | 明显小于显示器 | **PASS** |
| 2 | 普通最大化窗口 | `IsZoomed = true`，`frame` = `rcWork` | **PASS**（不误判） |
| 3 | 无边框全屏 `WS_POPUP` | `frame == rcMonitor` 完全一致，`IsZoomed = false` | **PASS** |
| 4 | 接近全屏但未覆盖 | inset 2px→全屏；6px→非全屏；12px→非全屏 | **PASS**（4px 容差边界实测） |
| 5 | 125% DPI 缩放屏全屏 | 感知时 `1920×1080` 识别成功；不感知时 `rcMonitor` 变 `1536×864` → 漏判 | **PASS** |
| 6 | 多显示器下副屏全屏 | 副屏 `frame == rcMonitor == 1920..4480`，左边界非 0 | **PASS** |
| 7 | 最小化窗口 | `IsIconic = true`，矩形在 `(-31992,-32000)` | **PASS**（不判全屏） |

### 2.4 DPI 虚拟化的量化证据（用例 ⑤）

这是本轮最有说服力的一组数字。同一块 125% 屏、同一个真全屏窗口：

| 进程 DPI 感知 | 报出的 `rcMonitor` | 窗口 `frame` | 判定 | 结论 |
|---|---|---|---|---|
| 否（unaware） | `1536×864` | `1920×1080` | `false` | **漏判** |
| 是（per-monitor-v2） | `1920×1080` | `1920×1080` | `true` | **正确** |

`1920 / 1536 = 1.25`，虚拟化比例与系统缩放倍率**严格一致**（套件断言误差 < 0.02）。两个坐标空间不一致时，真全屏会被判成非全屏——所以 `ensure_dpi_aware()` 不是优化项，是正确性前提。

在 100% 的副屏上同一测试不做任何处理就正确，这反证了漏判确实由缩放引起，而不是代码逻辑。

### 2.5 判定边界（务必按此理解）

本轮的"全屏"**只**指：**前台窗口的矩形完整覆盖它所在显示器的完整矩形（容差 4px），且未最大化、未最小化。**

这**不**等于"识别所有独占全屏游戏模式"。以下情形本实现没有覆盖，也不应被宣传为覆盖：

- Flip-model / exclusive 独占全屏：显示模式被切换，窗口可能不再是可见窗口，甚至前台窗口是桌面窗口
- 全屏但带黑边（窗口按显示器高度贴合、宽度留边）
- 跨两块显示器铺满（`frame` 无法等于任何单块显示器矩形）
- 游戏内无边框窗口使用了非显示器尺寸的渲染表面

Day 2 若需要"看视频/玩游戏时不要打扰"，必须在上述基础上另做判断，不能直接复用本结论。

---

## 3. 任务二：SelfWindow 识别

### 3.1 实现

| 要求 | 实现 |
|---|---|
| 获取自身 PID | `WindowsContextSource::new()` 里记录 `std::process::id()` |
| 前台窗口 PID | `GetWindowThreadProcessId(hwnd, &mut pid)` |
| 同进程 → `SelfWindow` | `if pid == self_pid { return Foreground::SelfWindow }` |
| **不依赖窗口标题** | 全程未调用 `GetWindowText`。注释写明理由：标题会被本地化、部分应用允许用户改写、裸窗口干脆没有标题 |
| 不能被归为 `Other` | 该分支在镜像名查询**之前**返回，连文件名都不读 |
| 不触发重复问候 | `GreetingGate` 只对学习样本放行，自身窗口样本一律 `false` |
| 短暂获得焦点不中断计时 | `SelfWindowGrace`：`self_window_grace_seconds = 30` |

```rust
// 规则是「超过」才中断，所以整 30 秒仍算容忍
let held_ms = sample.at_ms.saturating_sub(started);
if held_ms > self.grace_ms { SelfWindowState::BeyondGrace { held_ms } }
else                        { SelfWindowState::WithinGrace { held_ms } }
```

越界后**分类仍是 `SelfWindow`**，只是 `sessionContinues` 转 `false`——把"这是什么窗口"和"学习计时怎么办"两件事分开，符合任务要求。

### 3.2 真实 Tauri 窗口的三方对比（本轮关键证据）

用真实运行中的 Tauri 应用窗口（`desktop-companion.exe`，PID `2280`，HWND `1705784`），同一个窗口问三个不同的问题：

| # | 谁是"自身" | 分类结果 | `exe` 字段 | 说明 |
|---|---|---|---|---|
| 1 | 观察者自己（`selfPid=37584`） | `other` | `desktop-companion.exe` | 外人看它就是个其它应用 |
| 2 | **真实 Tauri PID**（`selfPid=2280`） | **`self_window`** | `""`（空） | 自己看自己 |
| 3 | 错误 PID（`selfPid=4`） | `other` | `desktop-companion.exe` | 对照组 |

```json
{"requestedPid":2280,"selfPid":37584,"focused":true,"hwnd":1705784,"stillForeground":true,"sampled":{"kind":"other","id":"","name":"","exe":"desktop-companion.exe","fullscreen":false}}
{"requestedPid":2280,"selfPid":2280,"focused":true,"hwnd":1705784,"stillForeground":true,"sampled":{"kind":"self_window","id":"","name":"","exe":"","fullscreen":false}}
{"requestedPid":2280,"selfPid":4,"focused":true,"hwnd":1705784,"stillForeground":true,"sampled":{"kind":"other","id":"","name":"","exe":"desktop-companion.exe","fullscreen":false}}
```

三行数据同时证了三件事：**分类由 PID 决定**（换 PID 换结果，窗口没变）；**不靠文件名**（第 2 行 `exe` 是空的，自窗口分支根本没读文件名就返回了）；**同类窗口不会退化**（第 3 行说明"不是自身"就老实回到 `other`，不会因为长得像就放行）。

### 3.3 30 秒容忍时间线（10 步，逐步实测）

```
{"atMs":0,     "state":"within_grace","heldMs":0,    "sessionContinues":true, "greeted":false}
{"atMs":10000, "state":"within_grace","heldMs":10000,"sessionContinues":true, "greeted":false}
{"atMs":29000, "state":"within_grace","heldMs":29000,"sessionContinues":true, "greeted":false}
{"atMs":30000, "state":"within_grace","heldMs":30000,"sessionContinues":true, "greeted":false}
{"atMs":31000, "state":"beyond_grace","heldMs":31000,"sessionContinues":false,"greeted":false}
{"atMs":45000, "state":"not_self","heldMs":null,"sessionContinues":true, "greeted":true}
{"atMs":46000, "state":"within_grace","heldMs":0,    "sessionContinues":true, "greeted":false}
{"atMs":50000, "state":"not_self","heldMs":null,"sessionContinues":true, "greeted":false}
{"atMs":80000, "state":"within_grace","heldMs":0,    "sessionContinues":true, "greeted":false}
{"atMs":120000,"state":"beyond_grace","heldMs":40000,"sessionContinues":false,"greeted":false}
```

四个语义点：

1. **恰好 30 秒不中断**（`atMs=30000` 仍 `within_grace`）——规则是"超过"才中断，不是"达到"。
2. **31 秒中断**（`atMs=31000` → `beyond_grace`），且分类仍是 `self_window`。
3. **计数会重算**：`atMs=45000` 回到学习软件后，`atMs=46000` 再回自身窗口时 `heldMs=0`，不是从 31 秒接着数。
4. **问候只发一次**：`atMs=45000` `greeted=true`；`atMs=50000` 再次回到学习软件时 `greeted=false`（120 秒冷却期内不重复）；整条 120 秒时间线只问候一次。

---

## 4. 任务三：前台应用实际验证（真实软件，非文件名模拟）

### 4.1 结果

| 软件 | 真实进程 | 实测输出 | 结果 |
|---|---|---|---|
| **VS Code** | `Code.exe` PID `14684` HWND `2097844` | `{"kind":"study","id":"vscode","name":"VS Code","exe":"Code.exe"}` | **PASS** |
| **Visual Studio** | `devenv.exe` PID `37816` HWND `1771074` | `{"kind":"study","id":"visual_studio","name":"Visual Studio","exe":"devenv.exe"}` | **PASS** |
| **Windows Terminal** | `WindowsTerminal.exe` PID `5164` HWND `2753596` | `{"kind":"study","id":"windows_terminal","name":"Windows Terminal","exe":"WindowsTerminal.exe"}` | **PASS** |
| **CLion** | `clion64.exe` PID `20648` HWND `262760` | `{"kind":"study","id":"clion","name":"CLion","exe":"clion64.exe"}` | **PASS** |
| **PyCharm** | — | 无 `pycharm64.exe`（仅存配置目录） | **NOT TESTED** |

四款全部由**真实安装的软件启动真实进程、真实窗口置前**，再由两路独立取证：`focus_window --sample`（生产分类器，本进程内）与 `context_probe --once`（独立进程）。两路结论一致。

VS Code：

```json
{"requestedPid":14684,"selfPid":37524,"focused":true,"hwnd":2097844,"stillForeground":true,"sampled":{"kind":"study","id":"vscode","name":"VS Code","exe":"Code.exe","fullscreen":false}}
{"atMs":4555828,"foreground":{"kind":"study","id":"vscode","name":"VS Code","exe":"Code.exe"},"idleMs":188,"fullscreen":false,"session":"active"}
```

Visual Studio：

```json
{"requestedPid":37816,"selfPid":28168,"focused":true,"hwnd":1771074,"stillForeground":true,"sampled":{"kind":"study","id":"visual_studio","name":"Visual Studio","exe":"devenv.exe","fullscreen":false}}
{"atMs":4540359,"foreground":{"kind":"study","id":"visual_studio","name":"Visual Studio","exe":"devenv.exe"},"idleMs":16,"fullscreen":false,"session":"active"}
```

Windows Terminal：

```json
{"requestedPid":5164,"selfPid":30160,"focused":true,"hwnd":2753596,"stillForeground":true,"sampled":{"kind":"study","id":"windows_terminal","name":"Windows Terminal","exe":"WindowsTerminal.exe","fullscreen":false}}
{"atMs":4488531,"foreground":{"kind":"study","id":"windows_terminal","name":"Windows Terminal","exe":"WindowsTerminal.exe"},"idleMs":141,"fullscreen":false,"session":"active"}
```

CLion：

```json
{"requestedPid":20648,"selfPid":17540,"focused":true,"hwnd":262760,"stillForeground":true,"sampled":{"kind":"study","id":"clion","name":"CLion","exe":"clion64.exe","fullscreen":false}}
{"atMs":4506343,"foreground":{"kind":"study","id":"clion","name":"CLion","exe":"clion64.exe"},"idleMs":0,"fullscreen":false,"session":"active"}
```

> 取证过程中确实出现过 `context_probe` 单独读到 `chrome.exe` 的情形（VS 与 CLion 各一次）：`focus_window` 已经确认聚焦成功，但在两次采样之间前台被其它进程抢走。这不是分类错误，而是**采样窗口外的焦点漂移**——`context_probe` 如实报告了当下真正在前台的窗口。重试后两路一致。这一点写出来，是因为"抢到焦点"和"保持焦点"是两件事，任何前台采样都要接受这个不确定性。

### 4.2 这一轮为什么能过（Day 1 卡在哪）

Day 1 把这三款标 `NOT TESTED`，理由是"本环境无法启动 GUI"。本轮把它查到底，四个真实原因，全部是环境问题而非代码问题：

| # | 现象 | 真因 | 处理 |
|---|---|---|---|
| 1 | `Code.exe` 启动即退，`--version` 输出 `v24.22.1` | 宿主 IDE（Electron）给子进程注入了 `ELECTRON_RUN_AS_NODE=1`，Electron 被强制当纯 Node 跑 | `env -u ELECTRON_RUN_AS_NODE -u NODE_OPTIONS` 启动 |
| 2 | 进程起了但渲染进程持续崩溃 | `ContextResult::kFatalFailure: Failed to create shared context for virtualization` → 渲染进程 `crashed, code: 5` | `--disable-gpu --disable-software-rasterizer --in-process-gpu` |
| 3 | 杀掉重开后新进程不建窗口 | VS Code 单实例：残留的无窗口进程会吞掉新启动请求 | 先 `taskkill //F //IM Code.exe` 清干净 |
| 4 | 抢到焦点后马上被抢回 | Windows 在前台**线程退出**时把焦点还给上一个窗口。`focus_window` 一拍完就退出，焦点随之弹回 | `--hold` 保活；或 `--sample` 在同进程内取样 |

第 4 条是本轮发现的最反直觉的一点，也是为什么"先拔出前台窗口再跑探针"这种写法永远测不到真东西：真正持有前台的是那个正在退出的进程。

### 4.3 `focus_window` 的抢焦点手法

后台进程默认无权 `SetForegroundWindow`。做法是附加到**当前前台窗口所属线程**的输入队列，借用它的输入状态：

```rust
AttachThreadInput(own_thread, foreground_thread, 1)  // 附加
BringWindowToTop(target);
SetForegroundWindow(target);
AttachThreadInput(own_thread, foreground_thread, 0)  // 解除
```

成功判据是 `GetForegroundWindow() == target`，**不是** `SetForegroundWindow` 的返回值——后者非零只表示"闪了一下任务栏"，不代表窗口真的到了前台。

---

## 5. 任务四：自动化测试

两个套件均为**每次运行都重新编译**（不再用"文件存在"当缓存守卫——源码改了却测旧二进制，是一种会静默发生的假通过）。

| 套件 | 断言数 | 结果 |
|---|---|---|
| `tests/context-fullscreen-e2e.mjs` | 24 | **24 / 24 通过，0 失败** |
| `tests/context-self-window-e2e.mjs` | 27 | **27 / 27 通过，0 失败** |
| `cargo test --offline`（lib + 集成） | 34 | **34 / 34 通过**（含 `self_window` 9 项单元测试） |

要求的 8 项覆盖逐条对位：

| 要求 | 对应断言 |
|---|---|
| 最大化不误判全屏 | `2 最大化窗口不误判为全屏`、`2 最大化窗口 IsZoomed 为真` |
| 无边框全屏正确识别 | `3 无边框全屏正确识别`、`3 全屏窗口矩形与显示器矩形完全一致` |
| 多显示器矩形计算 | `6 副屏矩形按副屏计算而非主屏`、`6 副屏左边界不为 0` |
| 自身窗口 PID 匹配 | `1 同进程窗口自分类为 self_window`、`1 判定依据是 pid 而非可执行文件名` |
| 自身窗口不触发 Other | `1 外部进程以所有者身份查询得到 self_window`、`1 同窗口在他人眼中不是 self_window 也不是 study` |
| 自身窗口不触发重复问候 | `5 自身窗口从不触发问候`、`5 冷却期内的第二次学习采样不重复问候` |
| 30 秒容忍时间正确工作 | `3 恰好 30 秒仍算容忍`、`3 31 秒超出容忍`、`3 容忍期越界后分类仍是 self_window` |
| 恢复外部学习窗口后状态正确 | `4 回到学习软件后状态为 not_self`、`4 再次回到自身窗口时容忍时间从零重新计时`、`4 恢复学习窗口后学习计时继续` |

### 5.1 测试为什么可信

- `fixture_window` 自己调 `CreateWindowExW` 造真实窗口，覆盖 `WS_POPUP` / `WS_OVERLAPPEDWINDOW` / 最大化 / 最小化 / 指定显示器 / 指定 inset / 指定 DPI 感知模式。
- 它**有意重复**声明 Win32 API，而不是复用库里的 `win32` 模块——测量工具和被测量代码共用一份声明时，声明写错就一起错，测不出来。
- 全屏用例断言的不只是结论，还有 `frame`、`monitor`、`workArea`、`zoomed`、`minimized`、`fullscreenIfWorkArea`，所以"为什么对/为什么错"都是可见的。

---

## 6. 已知限制

| 项 | 状态 | 说明 |
|---|---|---|
| 独占全屏游戏模式 | **未覆盖** | 只验证了"窗口矩形覆盖显示器"。Flip-model 独占全屏、跨屏铺满、带黑边全屏均未覆盖，见 §2.5 |
| 4px 容差 | 常量硬编码 | 仅在本机（125% + 100% 双屏）实测过；其它机器/其它主题的阴影差需重新标定 |
| 跨屏 DPI 混合窗口 | **未覆盖** | 窗口横跨两块不同缩放的屏幕时，`frame` 不等于任何单块显示器矩形，必然判非全屏 |
| 传感器接入应用 | **未接入** | Day 1 / 1.1 只建模块，`src/lib.rs` 未调用 `WindowsContextSource`。§3.2 的自身窗口结论是用真实 Tauri 的 PID 通过探针验证的，**不是**应用内自检 |
| 休眠 / 锁屏 | 未处理 | `SessionState` 已有 `Locked` / `Suspended` 变体但无人产出，`monotonic_ms` 与实际挂起的关系未验证 |
| PyCharm | **NOT TESTED** | 本机未安装 `pycharm64.exe`，仅存配置目录 |
| VS Code 可用性 | 环境受限 | 本环境 GPU 虚拟化异常，VS Code 渲染进程反复崩溃。**前台识别路径已实测通过**（真实 `Code.exe` 窗口真实置前），但不代表该编辑器在此环境中可正常使用 |
| 问候策略 | 仅门控，无策略 | `GreetingGate` 只管"能不能问候"，问候什么、多久一次、什么语气属 Day 2 |
| 学习计时 | **未实现** | 本轮只把"是否继续"信号做出来（`sessionContinues`），计时与状态机留给 Day 2 |

---

## 7. 修改文件列表

**新增（5）**

| 文件 | 行数 | 作用 |
|---|---|---|
| `desktop-companion/src-tauri/src/context/self_window.rs` | 351 | `ContextConfig` / `SelfWindowGrace` / `SelfWindowState` / `GreetingGate` + 9 项单元测试 |
| `desktop-companion/src-tauri/src/bin/fixture_window.rs` | 482 | 真实造窗：5 种窗口类型、指定显示器、inset、DPI 感知模式，输出几何与自/外双分类 |
| `desktop-companion/src-tauri/src/bin/focus_window.rs` | 227 | 真实抢焦点（`AttachThreadInput`），`--sample` 同进程取样、`--hold` 保活、`--self-pid` 切换视角 |
| `desktop-companion/tests/context-fullscreen-e2e.mjs` | 279 | 24 项断言，7 个用例 |
| `desktop-companion/tests/context-self-window-e2e.mjs` | 292 | 27 项断言，5 组场景 |

**修改（4）**

| 文件 | 改动 |
|---|---|
| `src/context/windows_source.rs` | 新增 `WindowGeometry`（含 `fullscreen_if_work_area` 反证入口）；`read_foreground` 委托 `classify_window(hwnd, self_pid)` 以便测试自建窗口；全屏判定改为 `!zoomed && !minimized && covers_within(frame, rc_monitor, 4)`；`ensure_dpi_aware` 转公开 |
| `src/context/mod.rs` | 导出 `ContextConfig`、`GreetingGate`、`SelfWindowGrace`、`SelfWindowState`、`WindowGeometry`、`window_geometry`、`ensure_dpi_aware`、`Rect` |
| `src/context/win32.rs` | `Rect` 加 `PartialEq, Eq`（供断言比对）；新增 `IsIconic` 声明；删除未使用的 `MONITORINFOF_PRIMARY` |
| `src/bin/context_probe.rs` | 启动即 `ensure_dpi_aware()`；新增 `--hwnd N [--self-pid P]`、`--grace-timeline --grace S` 模式 |

---

## 8. 隐私边界（相对 Day 1 无放宽）

| 项 | 结论 |
|---|---|
| 截屏 / 摄像头 | 不做 |
| 窗口标题 / 文档内容 | **不读**。`GetWindowText` 仍未使用；自身的识别按 PID，不按标题 |
| 源代码 / 文件内容 | 不读。只读进程镜像名（basename） |
| 键盘 / 鼠标内容 | 不读。只用 `GetLastInputInfo` 的时间戳 |
| 本轮新增能力的外溢 | 无。新增的 `focus_window` / `fixture_window` 是测试工具，不是随包发布的能力 |

---

## 9. 结论与下一步

Day 1 的两项基础能力已从"写了但没验"变成"验了且有反证"：

- 全屏判定有**双向反证**支撑（工作区矩形两个方向都错），不是"我用的是显示器矩形所以应该对"；
- 自身窗口判定有**真实 Tauri 窗口 + 改变 PID 就改变结论**的三方对照，不是"代码看起来是按 PID 比的"；
- 四款真实学习软件的前台路径全部实测命中，Day 1 的三个 `NOT TESTED` 已消除，只剩 PyCharm 因未安装而继续 `NOT TESTED`。

**待确认**：以上全部通过，是否进入 V0.4 Day 2（学习计时与场景状态机）？
