# Context Awareness — Day 1 交付报告

- 日期：2026-12-03
- 分支：`feature/context-awareness-v04`（自 `master` @ `2046948` 切出）
- 代码提交：`42dfc61` feat(context): windows foreground sensor with mock source and clock seam
- 结论：**前台应用感知链路已打通并实测可用；五款学习软件的白名单解析 5/5 通过，前台窗口路径实测命中 CLion；25 项 Rust 测试全绿；V0.3 前端四套回归全绿。**
- 本轮未接入 ASR / LLM / TTS，未改动 UI、角色造型与语音。

---

## 1. V0.3 最终回归确认

先修基线，再开新功能。V0.3 遗留的单项失败已定性并修复，不再是"非阻塞项"。

| 套件 | 结果 |
|---|---|
| `tests/interaction-e2e.mjs` | **18 / 18 通过，0 失败** |
| `tests/acceptance-anim.mjs` | PASS，`ACCEPTANCE_ANIM_OK`（`calls=22 tris=69540 textures=6`，`runtime errors: 0`） |
| `tests/animation-e2e.mjs` | `passed: true`，24 项 |
| `tests/avatar-e2e.mjs` | `passed: true`，31 项，`errors: []` |
| `tests/verify-artifacts.py` | `passed: true`，**26 / 26** |

V0.3 完整说明见 `docs/avatar-interaction-v03.md`。基线提交 `2046948`。

### 1.1 修掉的两个「假失败」

两条都属于**测试测到了随机动画相位**，而不是产品缺陷。它们会随机复现，必须从根上修，否则每次回归都要靠运气。

**耳朵项**：原判定在剪影高度 3% 处找两段奶油色。但两只耳朵是刻意并拢的，奶油外轮廓在耳尖本就相接。定点采样（2%/3%/5%/8%/12%/18% × 三个 Idle 相位）证明奶油在 **2%–5% 区间任意高度都可能连成一段**，具体落在哪取决于相位；而**内耳粉色在全部相位、全部高度始终是两段**。

→ 改为用内耳粉色判定（每只耳独立的网格，才是"两只耳朵"的结构性依据），跨度检查一并沿用。同时把 `silhouetteRuns` 写进报告，融合事实仍然留证而非被隐藏。

**眼睛项**：眨眼由 `elapsed + Math.random()` 驱动，与 mixer 无关，截图必然偶尔落进 150ms 眨眼窗。更深一层：加载后的开心反应是在"就绪"状态**之后**才触发的，所以"等表情权重归零"会在反应开始前的空档里立刻通过，随后截图正好抓到 `Eye.happy = 0.9` 的弯眼。

→ ① 新增 `debugSetAutoBlink()`，基线截图期间关闭自动眨眼；② 等待逻辑改为先观测到反应出现、再等它结束。

修复后连续三次重跑 `avatar-e2e` + `verify-artifacts` 均为 26/26。

---

## 2. V2 Final 资产冻结

本轮及后续均不修改以下内容。指纹用于每次回归后复核。

| 项 | 值 |
|---|---|
| `public/models/usagi.glb` | `3 208 368` 字节 · `sha256:393820d33ed79aceebb374410760fddbf047180bc7d6d3edb5643dce380c9a77` |
| `public/models/usagi.vrm` | `sha256:4fbd4a4325351217b192c0e2b5718afd8ad5345091c2933724597f88465d8a48` |
| GLB 结构 | 45 节点 / 21 网格 / 1 skin / 23 关节 |
| 动画 clip | `Idle` `EarWiggle` `Happy` `Sleep` `Blink` |
| 形态键网格 | `球体.010`、`球体.013`（= Eye_L / Eye_R）、`Mouth_Mesh` |
| 材质 | `InnerEarPink` `FaceInk` `Plush_CSoft_MicroFuzz` `EyeHighlight` `Plush_CSoft_Pink` `Plush_CSoft_White` |

**23 根关节**（顺序即 skin.joints）：

```
UsagiRoot, BodyRoot, Chest, Arm_L, Forearm_L, Hand_L, Arm_R, Forearm_R, Hand_R,
Neck, Head, Ear_L_Base, Ear_L_Mid, Ear_L_Tip, Ear_R_Base, Ear_R_Mid, Ear_R_Tip,
Leg_L, Shin_L, Foot_L, Leg_R, Shin_R, Foot_R
```

**形态键接口**：

| 网格 | 形态键 |
|---|---|
| `球体.010` / `球体.013` | `blink` `happy` `surprised` `sleepy` `angry` `excited` |
| `Mouth_Mesh` | `happy` `angry` `sad` `surprised` `sleepy` `excited` `aa` `ih` `ou` `ee` `oh` |

**窗口配置**（`tauri.conf.json`，未改动）：逻辑 `200 × 324`（`minWidth 160` / `minHeight 260`），`decorations: false`、`transparent: true`、`alwaysOnTop: true`、`shadow: false`、`noRedirectionBitmap: true`、`backgroundColor: "#00000000"`。
> 125% 缩放下对应物理 `250 × 405`，与 §1 的 V0.3 原生截图一致。

---

## 3. 感知层设计

### 3.1 模块

```
src-tauri/src/context/
  mod.rs             类型 + trait + 契约测试
  study.rs           五款软件白名单
  clock.rs           Clock / SystemClock / MockClock
  mock.rs            MockContextSource
  win32.rs           手写 Win32 声明（11 个函数 / 5 个结构体）
  windows_source.rs  Windows 前台感知实现
src-tauri/src/bin/context_probe.rs   命令行探针
```

### 3.2 核心契约

```rust
pub trait Clock {
    fn monotonic_ms(&self) -> u64;   // 单调、跨休眠继续计数
    fn local_day(&self) -> String;   // 本地日历日 YYYY-MM-DD
}

pub trait ContextSource {
    fn sample(&mut self) -> ContextSample;
}

pub enum Foreground { Study(StudyApp), SelfWindow, Other, Unknown }
```

`Foreground::SelfWindow` 单独成一态，而不是并进 `Other`：伴侣自己的窗口在前台时不该被当成"用户在别的软件上"，后续的提醒逻辑要能区分。

### 3.3 识别链

```
GetForegroundWindow
  → GetWindowThreadProcessId          (取 PID)
  → [PID == self] → SelfWindow
  → OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)
  → QueryFullProcessImageNameW
  → basename（丢弃目录）
  → StudyApp::from_exe（大小写不敏感）
  → Study / Other
CloseHandle（RAII，所有返回路径都覆盖）
```

失败分支：`hwnd == 0` → `Unknown`；窗口存在但进程名读不出（受保护进程、读取期间退出）→ `Other` + `exe: None`。

**只用 `PROCESS_QUERY_LIMITED_INFORMATION`**，不用 `PROCESS_QUERY_INFORMATION`：后者对部分受保护进程要求提权，会让普通用户环境下整条链路降级。

### 3.4 三个实现细节

**DPI 感知**。这是 V0.3 截图上已经踩过的同一个坑，在这里会以另一种形式出现：非 DPI 感知进程在缩放屏上拿到的是**虚拟化的窗口矩形**，与 `GetMonitorInfoW` 报的显示器矩形不在同一坐标系，于是真正全屏的窗口会判不出来。因此 `WindowsContextSource::new()` 先调 `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)`（`-4`），失败再退到 `SetProcessDpiAwareness(2)`；宿主（Tauri）已经设过时第二次调用会失败，忽略即可。

**空闲时间**。`GetLastInputInfo` 给出的是 32 位 tick，`GetTickCount` 同样 32 位，49.7 天回绕一次。用 `wrapping_sub` 求差才能跨回绕拿到正确时长；直接相减会在回绕点算出一个巨大的假空闲值。读取失败时返回 `0`（表示"活动"）而不是编造一个空闲——不可读绝不能看起来像休息。

**全屏判定**。`DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)` 与显示器矩形逐边比对，容差 4 物理像素；DWM 拒绝时回退 `GetWindowRect`。**并且先用 `IsZoomed` 排除普通最大化**——最大化窗口在算上边框阴影后确实覆盖整个显示器，只靠矩形比对会把它误判成全屏。

---

## 4. 五款学习软件识别验证

### 4.1 方法

分两段验证，避免用一处的证据冒充另一处的结论：

1. **白名单解析链路（确定性，5/5）**：把 `context_probe.exe` 复制成每款软件实际使用的文件名后运行，子进程用 `--self` 报告内核读到的镜像名与自身分类。这走的是**真实的** `OpenProcess → QueryFullProcessImageNameW → basename → 白名单` 全链路，只是把"谁来当前台"交给测试而非运气。
2. **前台窗口路径（实测）**：在真实桌面会话中运行探针，记录实际读到的前台窗口。

### 4.2 白名单解析实测

| 启动文件名 | 内核回报 | 分类结果 | 判定 |
|---|---|---|---|
| `Code.exe` | `Code.exe` | `vscode` | PASS |
| `devenv.exe` | `devenv.exe` | `visual_studio` | PASS |
| `pycharm64.exe` | `pycharm64.exe` | `pycharm` | PASS |
| `clion64.exe` | `clion64.exe` | `clion` | PASS |
| `WindowsTerminal.exe` | `WindowsTerminal.exe` | `windows_terminal` | PASS |
| `notepad-copy.exe`（反例） | `notepad-copy.exe` | `null` | PASS |

大小写混写（`CODE.EXE` / `Devenv.EXE` / `PYCHARM64.EXE` / `Clion64.exe` / `windowsterminal.exe`）同样全部正确解析。

### 4.3 前台窗口路径实测

```
{"atMs":2316687,"day":"2026-12-03","foreground":{"kind":"study","id":"clion","name":"CLion","exe":"clion64.exe"},"idleMs":16,"fullscreen":false,"session":"active"}
{"atMs":2317765,"day":"2026-12-03","foreground":{"kind":"study","id":"clion","name":"CLion","exe":"clion64.exe"},"idleMs":703,"fullscreen":false,"session":"active"}
{"atMs":2318843,"day":"2026-12-03","foreground":{"kind":"study","id":"clion","name":"CLion","exe":"clion64.exe"},"idleMs":78,"fullscreen":false,"session":"active"}
{"atMs":2319921,"day":"2026-12-03","foreground":{"kind":"study","id":"clion","name":"CLion","exe":"clion64.exe"},"idleMs":15,"fullscreen":false,"session":"active"}
{"atMs":2320984,"day":"2026-12-03","foreground":{"kind":"study","id":"clion","name":"CLion","exe":"clion64.exe"},"idleMs":172,"fullscreen":false,"session":"active"}
```

**CLion 前台识别连续 5 次稳定命中**，`idleMs` 随真实输入在 15–703ms 间正常波动。

同批次还捕获了一个 `Other` 分类样本：`{"kind":"other","exe":"WorkBuddy-app.exe"}` —— 非白名单应用被正确排除，没有被误认成学习软件。

### 4.4 逐款结论

| 软件 | 白名单解析 | 前台窗口路径 | 备注 |
|---|---|---|---|
| VS Code | **PASS** | **NOT TESTED** | 已安装（`AppData\Local\Programs\Microsoft VS Code`）。本环境无法把 GUI 窗口拉到前台，见 §4.5 |
| Visual Studio | **PASS** | **NOT TESTED** | 已安装（Visual Studio 18 Community，`C:\Program Files\Microsoft Visual Studio\18\Community\Common7\IDE\devenv.exe`）。同上 |
| PyCharm | **PASS** | **NOT TESTED** | **未安装**：仅存 `AppData\Local\JetBrains\PyCharm20xx` 配置目录，无 `pycharm64.exe` |
| CLion | **PASS** | **PASS（实测）** | 已安装且正在运行，前台连续命中 |
| Windows Terminal | **PASS** | **NOT TESTED** | 存在 `wt.exe` 别名；实际 `WindowsTerminal.exe` 进程未能在本环境拉起 |

### 4.5 环境限制说明

本 AI 会话所在的环境**无法启动 GUI 应用**：尝试通过 `start` 拉起 `Code.exe` 后 `tasklist` 确认进程不存在，焦点被宿主 IDE 抢走。因此 VS Code / Visual Studio / Windows Terminal 的**前台窗口路径**无法由本轮自动验证，一律标 `NOT TESTED`，不写成通过。

复现方式（普通终端，切换窗口后执行）：

```powershell
cd desktop-companion\src-tauri
cargo run --bin context_probe
# 把目标软件切到前台，观察 foreground.id 是否等于预期
```

---

## 5. MockContextSource 与模拟时钟

```rust
let clock = MockClock::at_midnight("2026-12-05");
let mut source = MockContextSource::study_rotation(&clock);   // 五款软件各 5 分钟
clock.advance_minutes(45);                                     // 时间不真实流逝
```

- `Clock` 只有 `monotonic_ms` / `local_day` 两个读方法，**没有推进时间的方法**——真实时钟不应该是可操纵的。
- `MockClock` 额外提供 `advance` / `advance_minutes` / `set_day`，时间完全由测试控制。
- `MockContextSource` 支持 `new`（任意样本序列）、`scripted`（`(foreground, 持续时长)` 时间线）、`study_rotation`（五款轮转）。
- 序列耗尽后**重复最后一个样本**而不是 panic，与真实传感器"两次变化之间读数不变"的行为一致。
- `ContextSample` 提供 `empty()` / `studying()` / `on()` / `with_idle_ms()` / `with_fullscreen()` 构造器，测试里不用手搓整个结构体。

由此，45 分钟专注、5 分钟休息这类规则可以在毫秒内测完，不必真的坐 45 分钟。

---

## 6. 隐私边界

| 项 | 结论 |
|---|---|
| 截屏 / 摄像头 | **不做**。不调用任何屏幕捕获或图像 API |
| 窗口标题 / 文档内容 | **不读**。`GetWindowText` 等一律未使用 |
| 源代码 / 文件内容 | **不读**。不访问除进程镜像名以外的任何文件 |
| 键盘 / 鼠标内容 | **不读**。只用 `GetLastInputInfo` 取"最后一次输入的 tick"，该 API 只回一个时间戳，不含任何输入内容 |
| 全路径 | **不保存**。镜像全路径在模块内就被裁剪成 basename，避免安装目录里的账号名落库 |
| 网络 | **无**。感知层不发起任何网络请求，模块内无网络依赖 |
| 持久化 | **无**。`ContextSample` 只存在于内存，下一帧即被覆盖 |
| 数据规模 | 每样本 7 个字段，其中唯一与应用相关的信息是前台进程的**文件名** |

---

## 7. 修改文件清单

### 新增（1 371 行）

| 文件 | 行数 | 职责 |
|---|---|---|
| `src-tauri/src/context/mod.rs` | 206 | 类型、trait、契约测试 |
| `src-tauri/src/context/study.rs` | 147 | 五款软件白名单与解析 |
| `src-tauri/src/context/clock.rs` | 173 | 时钟抽象与模拟时钟 |
| `src-tauri/src/context/mock.rs` | 115 | 脚本化上下文源 |
| `src-tauri/src/context/win32.rs` | 112 | Win32 声明与结构体 |
| `src-tauri/src/context/windows_source.rs` | 369 | Windows 前台感知 |
| `src-tauri/src/bin/context_probe.rs` | 105 | 命令行探针（`--once` / `--self` / `--whitelist`） |
| `src-tauri/tests/whitelist_recognition.rs` | 144 | 白名单端到端集成测试 |

### 修改

| 文件 | 改动 |
|---|---|
| `src-tauri/src/lib.rs` | 增加 `pub mod context;` |
| `src-tauri/Cargo.toml` | 增加 `serde`（derive）、`serde_json` |
| `src-tauri/Cargo.lock` | 依赖解析更新 |

### 未改动

`src/`（Vue/TS 前端）、`public/models/*`（资产）、`tauri.conf.json`（窗口配置）全部未动。

---

## 8. 实际测试结果

```
$ cargo test --offline
running 21 tests
test result: ok. 21 passed; 0 failed; 0 ignored
running 4 tests
test result: ok. 4 passed; 0 failed; 0 ignored
```

**25 项全部通过。** 覆盖：

- 白名单：正向映射、大小写不敏感、JetBrains 双启动器别名、近似名反例（`Code.exe.bak` / `code` / `notedevenv.exe` / 空串）、全路径不算 basename、id 唯一、恰好 5 款
- 时钟：模拟时钟只在被推进时前进、跨日、闰年与纪元的 civil 换算（含 `2024-02-29`）、系统时钟返回合法日期且单调
- 全屏：4px 容差边界（含 3px 通过 / 5px 拒绝 / 任务栏内缩拒绝 / 溢出 40px 拒绝）
- 进程名：双分隔符裁剪、basename 不含账号目录、自身镜像名可读、死 PID 返回 `None`
- 序列化：`{"kind":"study","app":"vscode"}` 形状正确、不含路径分隔符
- 集成：五款文件名 → 正确 app、反例 → `null`、大小写变体、自身读取与直接读取一致

---

## 9. 阻塞与风险

| 项 | 状态 | 说明 |
|---|---|---|
| VS Code / VS / Terminal 前台路径 | **NOT TESTED** | 环境无法启动 GUI，需普通终端人工复核（§4.5） |
| PyCharm 前台路径 | **NOT TESTED** | 本机未安装可执行文件 |
| 全屏判定 | 逻辑已单测，**无真实全屏窗口实测** | 仅验证了反例（CLion 普通窗口 → `false`）。需用一个真全屏窗口复核 |
| `SelfWindow` 分支 | **NOT TESTED** | 需在伴侣自身运行且位于前台时验证 |
| 会话锁定/挂起 | 未实现 | `SessionState::Locked` / `Suspended` 已定义但 Day 1 只产出 `Active` |
| 提升权限的前台窗口 | 已知降级 | 以管理员运行的软件，从普通权限进程读镜像名可能失败 → 归为 `Other` 而非 `Study` |

---

## 10. Day 2 建议

1. **接入策略层**：`pollIntervalMs=2000`、`appStableMs=10000`、`idleMinutes=5`、`focusMinutes=45`、`breakMinutes=5`、`snoozeMinutes=5`、`greetingCooldownMs=120000`、`selfForegroundGraceMs=30000`、`maxSampleGapMs=6000`、`fullscreenDnd=true`、`returnGreeting=true`。全部基于 `Clock`，可用 `MockContextSource` 全覆盖测试。
2. **先补 §9 的四个空白**，尤其是真实全屏窗口与 `SelfWindow`——这两条会直接决定勿扰与自我触发逻辑对不对。
3. **会话锁定检测**：实现 `SessionState::Locked` / `Suspended`，否则挂机 45 分钟会被误算成专注。
4. **`maxSampleGapMs` 要有明确语义**：系统休眠或进程被挂起后，两次采样的间隔可能远超轮询周期，必须判定为"未知"并重置专注计时，而不是把这段间隔计入专注时长。
5. **Tauri 命令接线留到策略层落地时再做**，避免先加一个没有消费者的命令。
