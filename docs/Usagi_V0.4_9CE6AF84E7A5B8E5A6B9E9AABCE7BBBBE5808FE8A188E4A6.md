# 乌萨奇 V0.4 · 场景感知与学习陪伴系统开发计划书

| 项目 | 内容 |
|---|---|
| 项目 | Usagi Desktop Companion（个人桌面 AI 陪伴助手） |
| 版本 | V0.4 / 计划书 v1.0 |
| 平台 | Windows 10/11，Tauri 2 + Rust + Vue 3 + TypeScript + Three.js |
| 开发方式 | 基于当前仓库增量开发，兼容现有动画与交互 |
| 核心交付 | 前台软件识别、有效学习计时、休息提醒、空闲休眠、返回问候、全屏免打扰、手动任务庆祝 |
| 默认参数 | 学习 45 分钟、休息 5 分钟、空闲 5 分钟、全屏免打扰开启、返回问候开启 |
| 建议排期 | 7 个开发日（按验收门推进，不是工期承诺） |
| 当前状态 | 计划设计；尚未检查最新仓库、编译或运行本版本 |

> **产品原则：陪伴，而非监督。** 乌萨奇应该安静地陪伴用户，在恰当的时候提供轻量反馈，而不是频繁打断学习。V0.4 全部使用本地规则，不依赖 ASR、LLM 或 TTS，不读取用户内容，不产生模型 API 费用。

## 1. 项目背景与开发边界

### 1.1 已有基础与前置检查

根据此前用户提供的开发报告及运行截图：

- Windows 透明悬浮窗口已实现；WebView2 曾初始化失败，随后用户确认恢复，最新截图显示宿主进程树正常并正在执行回归。
- V2 Final 角色资产已完成造型、材质与手脚优化，具备 23 根骨骼、微绒 PBR 材质、眼部和嘴部 Morph Targets；此前验收报告列出 Idle、Blink、EarWiggle、Happy、Sleep 五个 GLB clip。
- V0.2 历史实现中已有耳朵与身体控制器、跳跃等运行时动画。V0.3 最新反馈称十个身体区域覆盖正确，但最终回归结果尚未提供。
- 历史报告的行为口径不完全一致：较早的 Day 3 报告记录双击触发程序化跳跃，后来的 V2 Final 验收报告记录双击触发受惊耳朵反应。因此不以历史文件名或 clip 列表推断当前实现；Day 1 必须核对实际代码和运行时行为。

**进入 V0.4 的工程门槛：** 确认当前分支、HEAD、实际加载 GLB 的哈希、当前交互模块、原生窗口实时截图及 V0.3 回归结果。若仍有失败，先修复阻塞或明确记录非阻塞项，不把未执行的测试标记为通过。

### 1.2 本版本要做的内容

1. 检测当前活动应用及系统输入空闲时长。
2. 根据用户白名单识别学习/编程场景，自动开始或恢复学习计时。
3. 学习满 45 分钟时，以气泡和可复用的动画提醒休息；支持开始休息、稍后提醒和结束学习。
4. 休息 5 分钟结束后提供轻量返回提示，不强制继续学习。
5. 输入空闲满 5 分钟后进入休息/睡眠表现；回来时唤醒并问候一次。
6. 全屏时自动免打扰；支持手动免打扰、暂停计时、关闭感知。
7. 增加“完成任务”入口，触发一次庆祝动画并记入本地会话摘要。
8. 提供轻量设置、调试面板、当天累计学习时长及本地持久化。

### 1.3 明确不做

- 不重新建模、不调整材质、不改骨骼或 Morph Target 接口，不自动替换 V2 Final GLB。
- 不读取窗口标题、文档路径、代码、浏览器标签页、剪贴板、屏幕图像、键盘按键内容或麦克风。
- 不推断具体 CUDA 学习任务、编译是否成功或学习成果；VS Code 前台仅是学习/工作场景的代理信号。
- 不引入全局键盘监听、注入其他程序、管理员权限要求、云端活动日志、遥测、LLM、ASR、TTS。
- 不新增完整课程管理、知识库、长期记忆或 VS Code 扩展；预留事件接口即可。

## 2. 产品行为与默认配置

### 2.1 默认设置

| 设置 | 默认值 | 说明 |
|---|---:|---|
| awarenessEnabled | 首次明确启用后为 true | 新安装或升级首次展示说明；未确认前不采集 |
| focusMinutes | 45 | 一轮有效学习累计目标 |
| breakMinutes | 5 | 用户明确开始休息后的时长 |
| idleMinutes | 5 | 最近输入空闲阈值 |
| pollIntervalMs | 2000 | 单一后台采样循环 |
| appStableMs | 10000 | 前台应用稳定切换去抖 |
| snoozeMinutes | 5 | 稍后提醒所需额外有效学习时间 |
| greetingCooldownMs | 120000 | 问候最短间隔（建议初值） |
| selfForegroundGraceMs | 30000 | 乌萨奇自身窗口前台时保持上下文的最长时间 |
| maxSampleGapMs | 6000 | 超长采样间隔视为不可计时 |
| fullscreenDnd | true | 全屏自动免打扰 |
| returnGreeting | true | 从真实空闲或锁屏恢复后问候 |
| persistDailySummary | true | 仅存日期、累计时长、轮次和任务完成数 |

上述除用户明确指定的 45/5/5、白名单及两个开关之外，均为本计划提出的初始工程参数，应集中配置并通过测试调整。首次启用须由用户主动确认；之后记住开关。

### 2.2 学习软件白名单

| 应用 | 默认匹配 exe 文件名（不区分大小写） |
|---|---|
| VS Code | `Code.exe`（可选增加 `Code - Insiders.exe`） |
| Visual Studio | `devenv.exe` |
| PyCharm | `pycharm64.exe`、`pycharm.exe` |
| CLion | `clion64.exe`、`clion.exe` |
| Windows Terminal | `WindowsTerminal.exe`（实际安装环境确认前台所属进程） |

不按进程存在与否判定学习，不按 `python.exe`、`nvcc.exe` 等后台任务判定。只匹配前台窗口对应的可执行文件 basename。具体发行版、商店安装方式及前台宿主可能不同；调试面板只显示可归类的应用名或 Unknown，由用户自定义规则，不自动扩大白名单。

### 2.3 场景与预期表现

| 场景 | 状态/行为 | 乌萨奇表现 |
|---|---|---|
| VS Code 前台稳定 10 秒 | Study | 初次进入本轮学习时轻量问候，随后安静待机 |
| 白名单应用间切换 | 保持 Study | 不重新计时、不重复问候 |
| 切换浏览器或其他非白名单应用 | 暂停自动学习计时 | 保持已累积时长，非强制催学 |
| 点击乌萨奇 | 保持上一个有效上下文 | 短时交互不切换模式，也不将交互时间当学习时长 |
| 有效学习累计 45 分钟 | 生成 BreakDue 提醒 | 一次气泡 + 可选轻摇耳 |
| 接受休息 | Break | 5 分钟计时，安静休息 |
| 稍后提醒 | Study + Snoozed | 再累积 5 分钟有效学习后提醒 |
| 完成学习任务 | Celebrate 短动作 | Happy 或已存在的安全庆祝动作，显示“呀哈！又完成一个任务！” |
| 输入空闲满 5 分钟 | Rest | 停止学习计时，播放可用睡眠表现 |
| 从空闲/锁屏回来 | 自动恢复适当状态 | 问候一次；免打扰时丢弃问候 |
| 全屏游戏/视频 | DND | 暂停自动提醒与计时，不抢焦点，不覆盖全屏内容 |
| 今天不想学习 | Leisure 手动模式 | 停止学习提醒，保留自由互动；此阶段通过按钮切换 |

### 2.4 交互面板

默认桌面仍然只显示角色、气泡和紧凑状态提示。通过现有工具栏菜单或设置页进入“学习陪伴”，不新增常驻大窗口。

```text
学习陪伴  [已启用]
当前：学习中 · VS Code
本轮：18:32 / 45:00
今日：1 小时 26 分钟
[暂停] [完成任务] [结束学习]

设置：学习 45m | 休息 5m | 空闲 5m
      [✓] 全屏免打扰 [✓] 返回问候
      [编辑学习软件] [关闭场景感知] [清除学习记录]
```

提醒气泡只占用角色已有消息区域，不使用模态弹窗，不主动改变系统输入焦点。休息提醒带三个明确操作：开始休息 / 稍后提醒 / 结束本轮；气泡收起后仍可从学习面板查看待处理提醒。进入免打扰时隐藏气泡，退出后不补发过期问候或积压庆祝动作。

## 3. 技术架构

### 3.1 数据流与职责

```text
Windows APIs（仅本机元数据）
    ↓
WindowsContextSource：前台应用 / 空闲 / 全屏 / 锁屏 / 电源
    ↓
ContextEngine（Rust）：规则、去抖、模式优先级、计时、提醒
    ├── StudyTracker：本轮 / 今日 / 休息 / snooze
    ├── SettingsStore：本地配置与摘要
    └── Tauri IPC：命令 + 最新状态快照 + 一次性行为提示
            ↓
ContextManager（Vue / TS）：订阅、展示、用户操作
            ↓
CompanionPolicy / BehaviorArbiter：行为优先级、动画请求
            ↓
现有 UsagiScene / BodyController / EarController / Expression 控制层
            ↓
Three.js 实时渲染（V2 Final GLB 不变）
```

Rust 是上下文、模式、计时与持久化的唯一事实来源。前端只展示状态、接收用户输入和选择已存在的角色动作，不建立第二套权威学习计时器。动画层仍遵循 Transform 唯一写入者原则；如果项目已有状态机或交互仲裁，应扩展现有实现，而非并行创建冲突模块。

### 3.2 推荐目录（按实际仓库调整）

```text
 desktop-companion/
 ├── src-tauri/
 │   ├── Cargo.toml
 │   └── src/
 │       ├── lib.rs                      # 注册服务、命令、生命周期
 │       └── awareness/
 │           ├── mod.rs
 │           ├── types.rs                # IPC 类型、配置、快照
 │           ├── engine.rs               # 纯逻辑 reducer
 │           ├── source.rs               # ContextSource / Clock 接口
 │           ├── windows/
 │           │   ├── mod.rs
 │           │   ├── foreground.rs       # 窗口、进程分类输入
 │           │   ├── idle.rs             # 输入空闲时长
 │           │   ├── fullscreen.rs       # 多屏全屏判定
 │           │   └── lifecycle.rs        # 锁屏 / 休眠 / 恢复
 │           ├── classifier.rs
 │           ├── study_tracker.rs
 │           ├── storage.rs
 │           ├── service.rs              # 单任务采样与发布
 │           └── commands.rs
 ├── src/
 │   ├── awareness/
 │   │   ├── types.ts
 │   │   ├── contextClient.ts
 │   │   ├── useContextAwareness.ts
 │   │   └── CompanionPolicy.ts
 │   ├── components/
 │   │   ├── StudyPanel.vue
 │   │   ├── StudySettings.vue
 │   │   └── ContextDebugPanel.vue
 │   └── avatar/                        # 仅做最小接入
 ├── tests/
 │   ├── context-awareness-e2e.mjs
 │   ├── context-native-e2e.mjs
 │   └── fixtures/context-scenarios.json
 └── docs/
     ├── context-awareness-v04-plan.md
     ├── context-awareness-v04.md
     └── context-awareness-v04-acceptance.md
```

不要求完全按文件名拆分；以现有代码风格和实际模块职责为准。新依赖优先复用仓库现有 `windows`/`windows-sys`、Serde、异步运行时；按当前 Cargo.lock 选择兼容版本，不为本功能全量升级 Tauri 或 Three.js。

## 4. Windows 原生感知层

### 4.1 前台进程识别

实施步骤：`GetForegroundWindow` → `GetWindowThreadProcessId` → `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` → `QueryFullProcessImageNameW` → 提取 basename → 白名单分类 → `CloseHandle`（使用 RAII 包装）。

- 遇到 NULL HWND、退出中的进程、Access Denied、查询失败等返回 Unknown；不能按上一次学习应用继续累计。
- 自身主窗、设置窗及归属本应用的 HWND 标记为 SelfWindow；不要仅依赖 WebView2 的通用进程名。SelfWindow 不启动新会话，最多保持旧显示上下文 30 秒，不累计学习时长。
- 不遍历所有进程、不读取窗口标题、不记录进程绝对路径。可在内存缓存当前 HWND/PID 与分类，窗口变化时刷新，必要时定期复查以避免 PID 复用错误。
- 应用切换需稳定 10 秒才触发状态转换；计时资格依据当次有效采样与稳定分类，期间不补记候选应用的时间。发现非学习、Unknown 或全屏时立即暂停计时，无需等待去抖结束。

### 4.2 输入空闲检测

使用 `GetLastInputInfo` 获取当前 Windows 会话最近输入的 tick，不收集输入内容。正确设置 `LASTINPUTINFO.cbSize` 并检查返回值；用低 32 位当前 tick 与 `dwTime` 做 wrapping subtraction 处理回绕，遇到异常跳变或失败降级为 Unknown，不将错误值当成真实 5 分钟空闲。

空闲阈值是输入活动的代理，不等同于人的注意力；阅读和思考可能没有键鼠输入。用户应可暂停自动休眠或切换手动学习。当前设计会计入空闲阈值之前的时间，只在达到阈值后暂停，不声称准确测量认知专注时长。

### 4.3 全屏免打扰

采用可测试的启发式，而不是声称识别所有游戏：

1. 获取真实前台窗口，排除自身窗口、桌面 Shell、任务栏、不可见/最小化窗口。
2. 使用 `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)` 获取可见边界；必要时回退到 `GetWindowRect`，注意 DPI 坐标差异。
3. 使用 `MonitorFromWindow` + `GetMonitorInfoW` 获取对应显示器 `rcMonitor` 和 `rcWork`；统一到相同的物理像素坐标（不得混用 CSS 像素）。
4. 比较四边与显示器完整边界，初始容差 4 个物理像素；结合窗口样式、最大化/工作区边界排除普通最大化窗口。在任务栏自动隐藏等歧义情况下采用保守免打扰并提供手动覆盖。
5. 进入全屏立即关闭自动提醒，离开后稳定 2 个采样周期再退出 DND；支持多显示器、混合 DPI、负坐标显示器。
6. 若默认置顶的角色确实覆盖全屏窗口，通过现有窗口管理能力临时取消置顶，必要时在具备可靠托盘/快捷键恢复入口后隐藏；恢复原有用户置顶/可见性设置，不调用强制聚焦 API，不误恢复用户主动隐藏的窗口。

独占全屏、特殊游戏窗口、远程桌面等无法完全可靠识别，必须提供手动 DND。检测失败时 Unknown：暂停自动计时及主动提示，保留手动操作；不要伪造检测成功。

### 4.4 锁屏、休眠和恢复

- 在现有 Windows 生命周期处理能力上增加当前会话 `WTSRegisterSessionNotification` / `WM_WTSSESSION_CHANGE`（LOCK / UNLOCK）；配对注销。若缺少合适回调，用独立、具有消息循环的隐藏原生窗口，不能直接替换 WebView2 的窗口过程。
- 通过 `WM_POWERBROADCAST` 等已有或新接入的电源事件识别 suspend/resume。所有回调只向服务队列投递短事件，不阻塞 UI 线程。
- 锁屏、休眠、会话断开立即暂停学习和通知。恢复后等待新鲜有效样本，不自动补记锁屏/休眠时长。
- 若原生通知注册失败，应在健康状态明确提示，并以超长采样间隔防止误累计；不能将降级当作完整锁屏支持通过验收。
- 单任务生命周期：启用时启动、暂停时停止学习累计、关闭感知时停止所有系统采样、应用退出时取消任务并释放句柄/通知注册。重复启停不得产生多个采样任务。

### 4.5 采样接口（拟定 Rust 契约）

以下代码是接口设计，不是已经编译验证的源代码。内部用单调时钟与明确的 Unknown 表达，不把 OS 指针暴露给前端。

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Foreground {
    Study { app_id: String },
    Other,
    SelfWindow,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionState { Active, Locked, Suspended, Unknown }

#[derive(Clone, Debug)]
pub struct ContextSample {
    pub monotonic_ms: u64, // 进程内单调时钟，非 Unix 时间
    pub foreground: Foreground,
    pub idle_ms: Option<u64>,
    pub fullscreen: Option<bool>,
    pub session: SessionState,
}

pub trait ContextSource {
    fn sample(&mut self) -> ContextSample;
}

pub trait Clock {
    fn monotonic_ms(&self) -> u64;
    fn local_day(&self) -> String; // YYYY-MM-DD，用于本地摘要分桶
}
```

真实源与 MockContextSource 实现同一接口，避免 UI 测试依赖正在使用的真实软件。非 Windows 构建返回明确 Unsupported，允许纯逻辑测试编译，不假装具备原生能力。

## 5. 状态机与学习计时

### 5.1 分离持续状态、计时状态与瞬时动作

不要把学习、睡觉、跳跃和提醒都做成同一个互斥枚举，否则容易在用户点击角色或动画结束时丢失学习上下文。采用三个正交层：

| 层 | 状态 | 职责 |
|---|---|---|
| 陪伴模式 | `idle`, `study`, `rest`, `break`, `leisure`, `dnd`, `paused`, `unavailable` | 当前环境与用户意图决定的持久表现 |
| 学习计时 | `stopped`, `running`, `paused`, `break_due`, `on_break` | 本轮学习与休息的时间进度 |
| 瞬时行为 | `greet`, `break_reminder`, `break_finished`, `celebrate`, `wake` | 一次性反馈，可被仲裁、取消或丢弃 |

`rest` 是系统空闲引起的自动休息；`break` 是用户明确开始的 5 分钟休息。两者不是同一个概念。自动进入 Rest 不会偷偷清空学习轮次。

### 5.2 模式优先级

```text
锁屏 / 休眠 / 会话断开 / 感知不可用
    > 手动 DND / 已确认的全屏 DND
    > 用户手动暂停 / 休闲模式
    > 明确开始的休息 Break
    > 系统输入空闲 Rest
    > 学习应用 Study
    > 自由待机 Idle
```

补充约束：

- 关闭场景感知：停止 Windows 采样、自动计时及自动提示；角色恢复既有互动能力。
- 手动学习：用户可以主动开始学习，允许非白名单应用参与计时，仍受锁屏、休眠、DND、空闲规则约束。
- 手动模式不得绕过锁屏、休眠和自动全屏免打扰。退出手动模式时重新获取有效样本，不使用陈旧前台数据。
- 明确开始的休息优先于自动进入 Study；切换应用不得意外取消休息。
- 用户操作乌萨奇不能使后台持续运行的计时器重置。

### 5.3 学习轮次定义

**45 分钟指同一轮内的有效学习累计时间，不是从打开 IDE 开始计算的自然时间。** 短暂切换非学习应用、触碰乌萨奇、输入空闲或锁屏时暂停，恢复资格后接着累计。只有明确结束本轮或完成已开始的休息才结束/重置该轮。

允许学习时间增长的必要条件：

1. 场景感知已启用；本轮未被用户暂停或结束。
2. 当前会话 Active，且没有休眠/恢复待确认状态。
3. 空闲时间已知且小于 5 分钟。
4. 未进入 DND、Rest、Break、Leisure 或 Unavailable。
5. 当前有效前台为已稳定识别的学习软件，或用户开启手动学习；自身窗口和 Unknown 不累计。
6. 采样间隔正常，前后两次采样均符合计时资格。

计时算法要求：

```text
每次收到 sample 或生命周期事件：
    1. 检测时间戳是否倒退、采样间隔是否过长。
    2. 计算 delta = current_monotonic_ms - previous_monotonic_ms。
    3. 前后两次均具备学习资格、且 delta 合法：
       focus_elapsed += delta；today_total += delta。
    4. 其他情况不累计，保守地丢弃不确定的跨状态区间。
    5. 更新下一时刻的状态与稳定应用分类。
    6. 检查 focus_elapsed 是否跨过下一个提醒阈值。
    7. 发布最新状态；只在新事件产生时发出一次性提示。
```

使用单调时钟 `Instant` 或等价实现，不以 `Date.now()`、Unix 时间或 `setInterval` 的触发次数计算学习时长。休眠恢复和长间隔时丢弃未经观测的时间。2 秒采样会有边界误差，测试要求正常稳定场景误差不超过一个采样周期；跨状态区间允许保守少计并明确记录，不宣称秒级真实注意力监测。

### 5.4 提醒与休息逻辑

| 事件 | 状态变化 | 规则 |
|---|---|---|
| `focus_elapsed >= 45min` | `break_due` | 一次性提醒，学习仍可累计，不强制锁定用户 |
| `accept_break` | `on_break` | 从用户接受时开始 5 分钟休息；不扣减学习时间 |
| `snooze_break` | `running` | 设新提醒阈值为当前有效累计 + 5 分钟，而非当前墙钟 + 5 分钟 |
| `dismiss_break` | `running` | 本轮不再自动提醒，面板可主动开始休息 |
| `finish_session` | `stopped` | 保存已计时摘要，清空当前轮次；同一学习应用持续前台不自动开启新轮，直到手动开始或有效离开后重新进入学习场景 |
| `break_elapsed >= 5min` | 结束旧轮次 | 提示休息完成；用户可继续新一轮或自由休息 |
| `skip_break` | 结束旧轮次 | 用户明确结束休息，可重新开始学习 |

休息计时基于正常运行期间的单调时间，不要求键鼠输入；用户离开电脑本身也可以算休息。锁屏/休眠等不可观测区间保守暂停，恢复后继续剩余时间。DND 期间不发送完成气泡；若休息在 DND 中结束，只更新面板，不退出 DND。手动暂停时冻结学习/休息计时。所有一次性提醒以 `session_id + reminder_index` 或等效唯一 ID 去重；设置调整不能导致旧提醒反复出现。

**自动 Rest 规则：** 输入空闲达到 5 分钟 → 进入 Rest 并暂停学习计时；重新有输入且环境允许 → 唤醒并重新判断 Study/Idle。返回时只问候一次，2 分钟内不重复；启动应用、窗口重建、短暂切换应用不视为返回。锁屏/休眠恢复需要实际有效样本；DND 中返回不问候，解除 DND 不补发。

### 5.5 学习记录与持久化

V0.4 默认只保存轻量摘要，不引入数据库迁移负担。若项目已有可靠 SQLite/配置存储，则复用，不额外实现两套持久化。

```json
{
  "schemaVersion": 1,
  "days": [
    {
      "date": "2026-12-03",
      "focusSeconds": 2700,
      "finishedRounds": 1,
      "completedTasks": 2
    }
  ]
}
```

- 示例日期与数值仅为数据格式示意，不代表用户实际记录。
- 存放在 Tauri 应用数据目录；不把学习记录加入 Git、不上传、不包含窗口标题和完整路径。
- 配置更改立即保存；摘要建议每 30 秒及会话结束、正常退出时原子写入，使用临时文件 + 安全替换，处理 Windows 文件占用与写入失败。
- 跨本地午夜按日期拆分有效时间；若时区/日期发生变化，以新的本地日期分桶，不因墙钟变化产生负数或额外学习时长。
- 重启只恢复当天摘要和设置，不自动续算进程关闭期间的时间。本轮计时默认重新开始，不在 V0.4 恢复上次未完成轮次；退出前已计入的有效秒数仍保留。
- 存储文件损坏时保留备份并提示错误，使用安全默认值；首次启用状态不可因损坏自动变为开启。
- 提供清除学习记录入口，二次确认；清除时重置关联的当前计时快照，避免后台写回旧摘要。默认保留 90 天日级摘要（建议参数，可关闭持久化）。

## 6. Rust / TypeScript 接口契约

### 6.1 配置类型

以下为拟定前后端 JSON 契约，Rust 使用 `serde` 的 camelCase 序列化；实现时由单一 schema 或共享 fixture 保证一致。UI 修改参数后由后端验证，不能信任 WebView 传入的数值。

```typescript
export type ManualMode = 'auto' | 'study' | 'leisure' | 'paused' | 'dnd';

export interface StudyAppRule {
  id: string;
  displayName: string;
  exeNames: string[];
  enabled: boolean;
}

export interface AwarenessConfig {
  schemaVersion: 1;
  enabled: boolean;
  focusMinutes: number;
  breakMinutes: number;
  idleMinutes: number;
  fullscreenDnd: boolean;
  returnGreeting: boolean;
  autoRestEnabled: boolean;
  persistDailySummary: boolean;
  studyApps: StudyAppRule[];
}
```

建议参数校验：focus 15–90 分钟，break 1–30 分钟，idle 1–60 分钟；全部为整数。白名单匹配 basename，限制条目数量及名称长度，拒绝空名称和路径通配符。采样周期、去抖时间等工程参数置于内部配置，不开放任意高频采样设置。修改学习目标时保留本轮已学习时长；若新目标低于当前累计且本轮尚未提醒，可产生一次新提醒，已提醒则不重复触发。

### 6.2 状态快照与动作事件

```typescript
export type CompanionMode =
  | 'idle' | 'study' | 'rest' | 'break' | 'leisure'
  | 'dnd' | 'paused' | 'unavailable';

export type TimerState =
  | 'stopped' | 'running' | 'paused' | 'break_due' | 'on_break';

export interface ContextSnapshot {
  schemaVersion: 1;
  streamId: string;             // 每次后端服务实例生成，重启后变化
  revision: number;             // 同一 streamId 内严格递增
  enabled: boolean;
  mode: CompanionMode;
  manualMode: ManualMode;
  reason: string;               // 稳定的枚举 ID，如 app_study / fullscreen
  appId: string | null;         // 仅白名单 ID，未知或非学习应用不暴露原名
  idleSeconds: number | null;
  fullscreen: boolean | null;
  sessionState: 'active' | 'locked' | 'suspended' | 'unknown';
  timerState: TimerState;
  roundId: string | null;
  focusElapsedMs: number;
  focusTargetMs: number;
  breakRemainingMs: number | null;
  nextReminderAtFocusMs: number | null;
  pendingReminderId: string | null;
  today: {
    date: string;
    focusSeconds: number;
    finishedRounds: number;
    completedTasks: number;
  };
  health: {
    source: 'ok' | 'degraded' | 'unavailable' | 'disabled';
    code: string | null;
  };
}

export interface CompanionCue {
  streamId: string;
  id: string;
  revision: number;
  kind: 'greet' | 'wake' | 'break_reminder' | 'break_finished' | 'celebrate';
  expiresAtUnixMs: number;      // 仅用于短期提示过期判断，不用于学习计时
  roundId: string | null;
}
```

后端发送 `awareness:state` 和 `awareness:cue`（低频 JSON 事件），前端显示最新快照和消费一次性动作。快照事件按 2 秒采样周期发布或在命令/关键状态变化时立即发布；不把每帧动画状态传给 Rust。

前端订阅流程：先注册事件监听并缓存到达事件，再调用 `awareness_get_snapshot`，以 streamId + revision 合并同一服务实例内的状态；服务重启或重连时重新拉取快照，不能只比较跨实例 revision。Cue 需要去重和过期判断；若对应快照尚未到达，短暂缓冲后依据最新状态决定播放或丢弃。页面卸载、HMR 和窗口销毁时清理监听，避免重复问候。后端不为新订阅者回放历史 cue；尚未处理的休息提醒通过快照恢复到面板。

### 6.3 Tauri Commands

| 命令 | 参数 | 返回 | 用途 |
|---|---|---|---|
| `awareness_get_config` | 无 | AwarenessConfig | 初始化设置 |
| `awareness_set_config` | config | AwarenessConfig | 验证、保存并应用配置 |
| `awareness_get_snapshot` | 无 | ContextSnapshot | 初始化/恢复同步 |
| `awareness_set_mode` | mode | ContextSnapshot | 自动、手动学习、休闲、暂停、DND |
| `awareness_start_round` | 无 | ContextSnapshot | 明确开始新学习轮次；已有轮次则不重复创建 |
| `awareness_finish_round` | roundId | ContextSnapshot | 结束指定轮次；拒绝陈旧 ID |
| `awareness_accept_break` | reminderId? | ContextSnapshot | 主动开始休息或接受当前提醒 |
| `awareness_snooze_break` | reminderId | ContextSnapshot | 推迟当前提醒 |
| `awareness_dismiss_break` | reminderId | ContextSnapshot | 本轮不再提醒 |
| `awareness_skip_break` | roundId | ContextSnapshot | 用户明确结束休息 |
| `awareness_complete_task` | requestId | ContextSnapshot | 手动完成任务，重复 ID 幂等 |
| `awareness_clear_history` | confirm | ContextSnapshot | 清空学习摘要及关联计时 |

所有命令通过同一个串行化服务/reducer 更新状态；可以用消息队列或短持锁状态设计。不得在持锁期间执行长时间 IO、等待异步任务或推送 UI 事件。命令返回明确错误码（如 invalid_config、disabled、stale_reminder、storage_failed），不暴露用户路径或系统敏感错误数据。按照仓库现有 Tauri capabilities 与命令注册方式限制调用范围，不为本功能扩大文件系统、Shell 或网络权限。

前端调用示意：

```typescript
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { ContextSnapshot, CompanionCue } from './types';

export async function bindContext(
  onState: (state: ContextSnapshot) => void,
  onCue: (cue: CompanionCue) => void,
) {
  const offState = await listen<ContextSnapshot>(
    'awareness:state', ({ payload }) => onState(payload),
  );
  let offCue: (() => void) | undefined;
  try {
    offCue = await listen<CompanionCue>(
      'awareness:cue', ({ payload }) => onCue(payload),
    );
    onState(await invoke<ContextSnapshot>('awareness_get_snapshot'));
    return () => { offState(); offCue?.(); };
  } catch (err) {
    offState(); offCue?.();
    throw err;
  }
}
```

这里的 `onState`/`onCue` 由 `ContextManager` 实现前述版本合并与去重。Vue 生命周期必须处理异步注册尚未结束就卸载的竞态。浏览器开发预览使用同契约的 mock，不直接调用不存在的 Tauri IPC。

### 6.4 未来扩展事件（仅预留）

```typescript
export type LearningEvent =
  | { kind: 'task_completed'; source: 'manual'; requestId: string }
  | { kind: 'study_started'; source: 'manual' | 'awareness'; roundId: string }
  | { kind: 'study_finished'; source: 'manual' | 'break'; roundId: string };
```

V0.4 只支持本机可信 UI 触发，暂不开放 HTTP 端口、第三方任务上报、IDE 插件或远程事件接入。后续 VS Code 扩展、CUDA 练习结果、语音意图可通过明确授权的适配器生成结构化事件，而不是让场景感知扫描源代码。

## 7. 与现有角色动画和桌面交互集成

### 7.1 动画能力映射

| 意图 | 优先复用的表现 | 降级行为 |
|---|---|---|
| Study | Idle、自然眨眼、低频耳朵动作 | 静态待机 + 学习状态文本 |
| Rest | Sleep；若睡姿相交明显则使用 sleepy 表情 + 安静待机 | 困倦状态气泡 |
| Wake / Greet | 退出 Sleep、轻摇耳 | 仅问候气泡 |
| Break reminder | 轻微耳朵动作 + 气泡 | 气泡 |
| Celebrate | 已有 Happy/安全跳跃接口 | 开心表情 + 气泡 |
| DND | 取消自主动作、保持安静或降低置顶 | 不显示自动气泡 |

通过 Day 1 实测确定各动作的真实 API、状态名及可用 clip；不得为了匹配计划名称而重建骨骼或增加 GLB 动画。Sleep 双耳相交若仍存在，先选择已可用的安全休息表现，单独记录资产/动画问题。

### 7.2 行为仲裁

```text
系统抑制（锁屏、休眠、DND）
    > 用户显式停止 / 复位
    > 正在进行的直接交互（拖拽、摸头、点击）
    > 用户手动完成任务庆祝
    > 自动提醒 / 返回问候
    > 持续模式姿态与随机待机
```

- Rust 输出意图，不发送骨骼角度和模型变换；Vue 层通过现有交互或动画仲裁器执行。
- 保留已有 Body/Ear/Expression 唯一写入者；AnimationMixer 与程序化控制需沿用原项目的轨道过滤、写入优先级和复位策略。
- 自动动作不能打断拖拽或摸头；设置短 TTL，过期即丢弃，不形成长队列。
- 系统抑制优先取消自动动作和提示，手动 DND 仍允许必要的设置操作。全屏退出时按当前上下文恢复，不强制播放错过的提醒动画。
- 现有单击、双击、十个区域交互、窗口拖动语义保持原样；如需改动须单独说明与验证，不借 V0.4 重做 V0.3。

## 8. 逐日实施计划（7 个开发日）

每一天先核对现有实现，再新增最小必要代码，完成测试和提交后进入下一天。若前一日存在阻塞性失败，则停在当前验收门。

| 日期 | 目标 | 核心产物 | 验收门 |
|---|---|---|---|
| Day 1 | 基线审查与原生感知 | WindowsContextSource、mock、基线报告 | 五类学习应用识别；异常不误累计；V0.3 通过或有明确阻塞 |
| Day 2 | 场景规则与生命周期 | 分类器、去抖、全屏/锁屏/休眠事件 | 多屏、SelfWindow、Unknown、锁屏与恢复正确 |
| Day 3 | 学习计时及休息提醒 | ContextEngine、StudyTracker、模拟时钟测试 | 45/5/5 分钟逻辑通过，无休眠补记或重复提醒 |
| Day 4 | IPC 与学习面板 | Commands、状态事件、设置页、mock UI | UI 与后端状态一致，配置可持久化，监听无重复 |
| Day 5 | 角色主动陪伴 | CompanionPolicy、现有动画接入 | 自动入学、睡眠、唤醒、问候、庆祝和免打扰均可体验 |
| Day 6 | 本地摘要及原生集成 | 日级记录、窗口行为、debug/release 验证 | 数据可清除、不会抢焦点、全屏不被角色遮挡 |
| Day 7 | 全量回归与交付 | 验收报告、测试产物、用户说明、回滚点 | 阻塞测试全部通过、资产哈希不变 |

### Day 1 — 基线审查与 Windows 前台检测

- [ ] 阅读现有开发计划、V2 Final 验收报告、V0.3 交互实现和测试入口；确认实际仓库路径、分支及提交。
- [ ] 运行当前构建、互动回归与真实 Tauri/WebView2 验证，输出全新截图；验证当前双击/跳跃等运行时行为，建立行为契约。
- [ ] 记录正式 GLB SHA256、骨骼与表情接口、窗口配置、已有控制器及 idle/sleep 行为；冻结资产。
- [ ] 创建 feature/context-awareness-v04 分支（如已有分支则复用）；实现 `ContextSource`、`MockContextSource`、`Clock`。
- [ ] 获取真实前台 HWND/PID 与 exe basename；接入最小权限进程查询、句柄回收与自身窗口排除。
- [ ] 用最小调试输出确认五种白名单应用的实际 exe 匹配；未安装的软件用 fixture 验证并标注实机 NOT TESTED。

**产物：** `docs/context-awareness-day1.md`、基线测试日志、原生截图、感知层单元测试。此日不改 UI、角色造型或语音。

### Day 2 — 分类、全屏与生命周期

- [ ] 实现应用分类器、10 秒稳定去抖、SelfWindow 处理。
- [ ] 实现 `GetLastInputInfo` 空闲计算与 tick 回绕测试。
- [ ] 实现全屏启发式及多显示器、DPI 和普通最大化窗口的区分。
- [ ] 接入锁屏、休眠、会话恢复通知；处理注册失败和采样长间隔。
- [ ] 增加服务生命周期管理：只运行一个采样任务，可启停、可退出。

**产物：** `docs/context-awareness-day2.md`、原生感知测试、分类规则 fixtures。

### Day 3 — 学习计时引擎

- [ ] 实现纯逻辑 reducer、模式优先级、有效时间累积与当前轮次 ID。
- [ ] 实现 45 分钟提醒、5 分钟休息、5 分钟空闲 Rest。
- [ ] 实现稍后提醒、忽略、结束、暂停、手动学习与休闲模式。
- [ ] 实现提醒 ID 去重、时钟跳跃保护和恢复策略。
- [ ] 使用模拟时钟推进到 44:58、45:00、50:00 等边界，不实际等待 45 分钟。

**产物：** `docs/context-awareness-day3.md`、Rust 计时/状态机单元测试及时间线日志。

### Day 4 — IPC、设置和学习面板

- [ ] 注册 Commands/Events，确保配置验证、状态版本号、生命周期清理。
- [ ] 增加首次启用说明、开关、白名单编辑、时长设置与手动模式。
- [ ] 增加紧凑学习面板：当前模式、本轮/今日累计、暂停、结束、完成任务。
- [ ] 实现休息提醒三个操作；浏览器 mock 与原生 IPC 使用同一类型契约。
- [ ] 增加仅 debug 模式可用的场景模拟面板；生产模式不暴露模拟原生状态的命令。

**产物：** `docs/context-awareness-day4.md`、组件截图、IPC 与前端 E2E 日志。

### Day 5 — 主动陪伴与动画集成

- [ ] 复用现有交互仲裁器实现 Study、Rest、Wake、Greet 和 Break 的角色反馈。
- [ ] 实现手动“完成任务”触发一次 Happy/庆祝反馈；不自动推断 CUDA 任务完成。
- [ ] 调整自动行为冷却、TTL、提示优先级与退出状态复位。
- [ ] 验证用户正在拖动或摸头时不会被自动提醒打断。
- [ ] 验证 DND 不播放自动动作、不堆积气泡，退出后正常恢复。

**产物：** `docs/context-awareness-day5.md`、原生操作录屏或连续截图、动作冲突测试结果。

### Day 6 — 持久化与真实桌面体验

- [ ] 保存用户设置和日级学习摘要，处理跨午夜、重启、写入失败和清空记录。
- [ ] 实测 VS Code → 浏览器 → Terminal → 乌萨奇自身 → 全屏 → 返回的完整流程。
- [ ] 实测锁屏/解锁、休眠/恢复（需用户允许），确认不误计时。
- [ ] 验证全屏应用不被乌萨奇覆盖，窗口置顶与可见性恢复正确，角色不主动抢焦点。
- [ ] 运行真实 Tauri debug/release；若环境阻塞，记录 NOT TESTED，不用旧截图代替。

**产物：** `docs/context-awareness-day6.md`、原生验证脚本、真实运行截图、数据存储检查记录。

### Day 7 — 回归、性能与版本冻结

- [ ] 跑 Rust 单元测试、前端构建、场景感知 E2E、V0.2/V0.3 和 V2 Final 回归。
- [ ] 对比启用/关闭功能时的 CPU、内存、GPU 渲染资源及句柄数量。
- [ ] 执行至少 60 分钟常驻测试；反复启停、窗口重建、切换软件、触发动作，检查资源增长。
- [ ] 确认 GLB 哈希、骨骼/Morph Target 接口和原有交互行为未变。
- [ ] 更新用户说明、隐私说明、已知限制、回滚命令和验收报告；生成明确提交 ID。

**产物：** `docs/context-awareness-v04.md`、`docs/context-awareness-v04-acceptance.md`、测试日志、截图及版本标签（仅验收通过并获人工确认后创建）。

## 9. 调试工具与模拟时钟

建议沿用现有 `?debug=1` 或等价的 debug 入口，并在原生开发构建中显示以下字段：

- 前台应用类别（仅白名单显示名 / Other / Self / Unknown），稳定候选与稳定时长。
- 空闲秒数、全屏判定、锁屏/休眠状态、原生采样健康状态、最近采样间隔。
- 当前模式及 reason、手动模式、轮次 ID、学习时长、下一次提醒阈值、休息剩余。
- 当前动画意图、仲裁拒绝原因、cue ID、丢弃原因、活动监听/任务数。
- 模拟按钮：Study App / Other App / Self Window / Fullscreen / Idle 5m / Return / Lock / Unlock / Suspend / Resume / +2s / +45m / Complete Task / Reset Mock。

真实模式不得接受模拟状态；模拟模式使用独立的 in-memory store 或测试目录，不污染正式学习记录。`+45m` 要通过重复生成符合条件的 2 秒样本（或纯逻辑的等效受控推进）来验证时间累计，不把 45 分钟伪装成一个正常采样间隔，因后者应被长间隔保护丢弃。

## 10. 验收测试矩阵

### 10.1 功能与状态机（P0，阻塞发布）

| ID | 测试场景 | 预期结果 |
|---|---|---|
| CTX-01 | 首次启动未授权启用 | 不启动前台/空闲采样，不生成学习记录 |
| CTX-02 | 逐一注入五类学习软件 | 均正确匹配，不区分 exe 大小写；未知 exe 不匹配 |
| CTX-03 | 学习软件在前台仅 8 秒 | 不进入稳定 Study、不累计这 8 秒 |
| CTX-04 | 学习软件前台稳定 10 秒 | 进入 Study，后续合法时间开始累计 |
| CTX-05 | 白名单内应用切换 | 不重置轮次、不重复问候；不确定过渡区间保守少计 |
| CTX-06 | 切到非白名单应用，再回来 | 立即停止累计；稳定恢复后继续原轮次 |
| CTX-07 | 点击自身窗口，随后回到 IDE | 保留短时上下文，不重复创建学习轮次，不累计自身交互时间 |
| CTX-08 | 前台查询失败或空闲未知 | 不继续错误累计，健康状态可见 |
| CTX-09 | 输入空闲达到 300 秒 | Rest，停止学习计时；无强制焦点变更 |
| CTX-10 | 空闲 299 秒 / 300 秒边界 | 按已知样本和阈值确定状态，不误触发提前休眠 |
| CTX-11 | 从 Rest 返回 | 恢复适当模式，问候一次；冷却期内不重复 |
| CTX-12 | 全屏进入/退出 | 立即抑制提醒；稳定退出后恢复，DND 时长不计入学习 |
| CTX-13 | 普通最大化、次屏全屏、混合 DPI | 最大化不误判；全屏正确识别或明确记录降级 |
| CTX-14 | 锁屏 10 分钟后解锁 | 锁屏时间不计入；仅新鲜样本可恢复学习 |
| CTX-15 | 休眠/断连 1 小时后恢复 | 不补记 1 小时，不出现积压提醒 |
| CTX-16 | 采样间隔超过 6 秒、时钟倒退 | 丢弃异常时间，计时无负值或突增 |
| CTX-17 | tick 回绕、OS 查询异常 | 空闲计算正确或降级 Unknown |
| CTX-18 | 累积 44:58 → 45:00 | 恰好一次休息提醒；边界误差 ≤ 正常采样周期 |
| CTX-19 | 达标后继续学习 2 分钟 | 有效学习继续累计，不重复弹出同一提醒 |
| CTX-20 | 点击开始休息 | 进入 5 分钟 Break，学习时长冻结 |
| CTX-21 | 休息满 5 分钟 | 结束当前轮次，允许用户继续或休闲；仅一次完成提示 |
| CTX-22 | 稍后提醒 5 分钟期间切换软件 | 只按后续有效学习时间计算，不按墙钟补发 |
| CTX-23 | 本轮忽略提醒 | 不再主动提示，可手动开始休息 |
| CTX-24 | 手动结束后 IDE 持续前台 | 不自动重启刚结束的轮次 |
| CTX-25 | 手动休闲/暂停/DND | 不再自动催学，解除后按规则恢复 |
| CTX-26 | 手动学习非白名单应用 | 允许计时，仍受系统安全门和输入空闲约束 |
| CTX-27 | 用户点击完成任务，重复 requestId | 完成数只加一次，庆祝最多一次 |
| CTX-28 | 关闭场景感知 | 停止采样/自动计时/自动提示，已有互动继续可用 |
| CTX-29 | 休息提醒在 DND 中产生或过期 | 不弹窗、不补发过期动画，面板保留可处理状态 |
| CTX-30 | 自动动作与摸头/拖动同时出现 | 直接交互优先，自动动作不会破坏姿态 |
| CTX-31 | 跨午夜、日期前后调整 | 日级分桶正确，不增造时长 |
| CTX-32 | 配置和摘要正常重启 | 设置与历史保存，不补记退出期间时间 |
| CTX-33 | 清除历史、损坏文件、存储失败 | 不写回旧记录；备份/错误提示可靠 |
| CTX-34 | IPC 重复事件、乱序、服务重启 | 最新状态正确，cue 不重复播放 |
| CTX-35 | 反复启停 30 次、页面重载 | 最多一个采样任务；监听及时注销 |
| CTX-36 | 隐私与生产构建 | 无窗口标题/代码/截图/按键内容采集，无云端上传；生产无模拟命令 |

### 10.2 原生桌面验收（P0）

| ID | 操作 | 通过标准 |
|---|---|---|
| NATIVE-01 | 启动 debug 与 release 原生窗口 | WebView2 内容层正常，透明背景和角色渲染可见 |
| NATIVE-02 | IDE 切换与学习面板操作 | 前台识别正确，乌萨奇操作不破坏上下文 |
| NATIVE-03 | 进入全屏视频/游戏 | 无自动气泡，无覆盖，无强制抢焦点 |
| NATIVE-04 | 退出全屏/手动解除 DND | 原有窗口置顶和可见性正确恢复，不重复问候 |
| NATIVE-05 | 锁屏/解锁、休眠/恢复 | 生命周期状态、有效计时和恢复表现正确 |
| NATIVE-06 | 白色/深色桌面、不同 DPI | 角色和气泡无明显裁切，按钮可操作 |
| NATIVE-07 | 关闭感知、退出、重启应用 | 后台任务释放、句柄稳定、设置正确持久化 |
| NATIVE-08 | 真实截图校验 | 截图、进程 ID、时间戳均来自本次运行，不使用旧截图 |

独占全屏、未安装的 IDE、远程桌面等真实测试环境若不具备，应明确标记 NOT TESTED，列出 mock 覆盖情况与风险；不可将 mock 通过冒充实机通过。普通个人使用可接受非目标场景的兼容性缺口，但核心原生窗口、全屏、锁屏、计时与隐私测试不得跳过。

### 10.3 现有功能回归

- [ ] 现有 V2 Final GLB 能加载，SHA256 不变，骨骼/Morph Targets 不被改动。
- [ ] Idle、Blink、EarWiggle、Happy、Sleep 与现有程序化动作正常。
- [ ] 十个身体区域命中及 V0.3 单击、双击、拖拽、抚摸等实际行为保持基线。
- [ ] 复位与窗口失焦时无姿态残留；无新增网格穿插或耳骨写入冲突。
- [ ] 原生窗口透明、置顶、拖动、最小化、关闭、角色导入等原有功能正常。
- [ ] 运行仓库现有的 build、资产/动画/交互/像素测试，不能删减失败断言以获得通过。

### 10.4 性能与稳定性（建议工程预算）

| 指标 | V0.4 建议预算 / 通过标准 |
|---|---|
| 原生感知采样 | 默认 0.5 Hz，非必要不增加频率 |
| 平均 CPU 增量 | ≤ 1 个百分点的整机 CPU 使用率（目标机器同条件对照） |
| 常驻内存增量 | ≤ 20 MiB，排除首次打开设置面板的合理缓存，记录采样口径 |
| Draw Calls / 三角面 | 感知层不新增角色几何体；相同待机视角与资产基线一致 |
| 资源生命周期 | 反复 30 次启停无任务、监听、HANDLE 持续累积 |
| 稳定性 | 至少 60 分钟对照运行，无崩溃、无重复提示、无显著持续内存增长 |
| 网络 | V0.4 不新增云端请求及遥测 |

性能数据应注明设备、系统、DPR、窗口大小、前后台、debug/release、采样区间与统计方法。预算是新增模块的设计目标，不是当前实测结果；不通过时定位成本来源并记录实际值，不能直接宣称达标。

### 10.5 建议执行命令

在真实仓库目录下执行，脚本名称以 Day 1 核对为准；下方新增测试脚本是本计划目标，不是假设已经存在。

```powershell
# 现有构建与 Rust 测试
npm run build
cargo test --manifest-path src-tauri/Cargo.toml

# V0.4 拟新增测试（创建后执行）
node tests/context-awareness-e2e.mjs

# 真实 Tauri 开发环境：仅测试时打开 CDP，正常运行不要暴露调试端口
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9333'
npm run tauri -- dev
# 另开 PowerShell 执行仓库实际的原生 E2E 及截图检查
# 验证结束后退出程序并关闭测试端口
Remove-Item Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS -ErrorAction SilentlyContinue

# 正式构建，沿用已有项目打包配置
npm run tauri -- build
```

CDP 测试仅限本机，确保不对外开放；测试前归档旧证据或使用独立 run ID 目录，截图必须与本次进程和时间对应。测试完成后清除临时设置并恢复用户配置。

## 11. 发布与回滚

### 11.1 Definition of Done

- [ ] 用户指定默认值 45/5/5、五类白名单、全屏 DND、返回问候全部生效。
- [ ] P0 功能测试、核心原生桌面测试、既有回归全部 PASS；不能有未说明的 FAIL 或 NOT TESTED。
- [ ] 首次启用、随时暂停/关闭、数据清除、无内容采集、无上传等隐私要求验证通过。
- [ ] 角色资产哈希与 V2 Final 基线一致，所有现有交互保留。
- [ ] 输出 debug 与 release 验证证据、性能对照结果和已知限制。
- [ ] 提供可禁用功能的配置开关及代码版本回滚点。

### 11.2 交付目录

```text
docs/
├── context-awareness-v04-plan.md
├── context-awareness-v04.md
├── context-awareness-v04-acceptance.md
└── context-awareness-day1.md ... day6.md

tests/artifacts/context-awareness/<run-id>/
├── baseline.json
├── state-timeline.json
├── unit-test.log
├── browser-e2e.log
├── native-e2e.log
├── performance.json
└── screenshots/
```

验收报告每条包含测试 ID、期望、实测、PASS/FAIL/NOT TESTED/N/A、日志或截图路径及运行环境。N/A 需给出确切理由。不得因为缺少名为 Jump 的 clip 而忽略项目实际存在的程序化跳跃回归。

### 11.3 回滚策略

- 开发前保存基线 commit、当前正式资产 hash 与配置备份。
- 每个验收门单独提交，不混入无关美术资产或依赖升级。
- 若 V0.4 有问题，优先关闭 awareness 开关，验证 V0.3 原行为仍可运行。
- 若需代码回退，按实际 Git 提交使用新分支或 `git revert`，保留用户数据；不使用会丢失未提交修改的强制 reset。
- 配置采用 schemaVersion；不支持的新版本配置保留备份并以未启用安全状态启动。禁止无条件覆盖现有设置。

## 12. 官方技术参考

以下文档用于核对 API 与边界条件，实施时应以仓库实际依赖版本、Windows SDK 和当前官方文档为准：

- [Microsoft Win32：GetForegroundWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getforegroundwindow)
- [Microsoft Win32：GetWindowThreadProcessId](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getwindowthreadprocessid)
- [Microsoft Win32：QueryFullProcessImageNameW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-queryfullprocessimagenamew)
- [Microsoft Win32：GetLastInputInfo](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getlastinputinfo)
- [Microsoft Win32：DwmGetWindowAttribute](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/nf-dwmapi-dwmgetwindowattribute)
- [Microsoft Win32：WTSRegisterSessionNotification](https://learn.microsoft.com/en-us/windows/win32/api/wtsapi32/nf-wtsapi32-wtsregistersessionnotification)
- [Microsoft Win32：WM_POWERBROADCAST](https://learn.microsoft.com/en-us/windows/win32/power/wm-powerbroadcast)
- [Tauri 2：Calling Rust from the Frontend](https://v2.tauri.app/develop/calling-rust/)
- [Tauri 2：Calling the Frontend from Rust](https://v2.tauri.app/develop/calling-frontend/)

## 附录 A：交给 WorkBuddy / Codex 的 Day 1 执行指令

```text
阅读 docs/context-awareness-v04-plan.md，执行 Usagi V0.4 Day 1。

1. 先确认实际工作区、Git HEAD、V0.3 最终回归与原生窗口验证结果。
2. 核对现有 V2 Final GLB SHA256、真实动画控制器与交互入口；特别确认双击/跳跃的当前行为，不以 GLB clip 名称代替运行时测试。
3. 保留旧资产与所有已有功能，建立 feature/context-awareness-v04 分支或复用已存在的开发分支。
4. 新增可测试的 ContextSource / MockContextSource / Clock 接口。
5. 使用 Windows 原生 API 获取前台进程并按 exe basename 识别五个学习软件，处理自身窗口、NULL HWND、Access Denied 等异常。
6. 首次未启用场景感知时禁止采集；只使用本机元数据，不记录窗口标题、源代码、屏幕图像、键盘内容，不上传任何数据。
7. 运行真实原生验证与现有回归，新增分类单元测试；记录未安装软件的实机测试限制。
8. 输出 docs/context-awareness-day1.md，包含修改文件、基线 hash、真实测试结果、阻塞事项、提交 ID 及 Day 2 建议。

本轮只做 Day 1，不提前开发 Day 2–7，不改模型/材质/骨骼，不接 ASR/LLM/TTS，不重新搭建项目。若 V0.3 原生回归仍存在阻塞，先报告并修复基线问题，不标记虚假通过。
```

## 附录 B：开发路线更新

| 版本 | 目标 |
|---|---|
| V0.3 | 现有桌面互动系统（先补齐最终回归证据） |
| V0.4 | 本地场景感知与学习陪伴（本计划） |
| V0.5 | 本地 ASR + LLM + 云端 TTS + 嘴型同步 |
| V0.6 | 学习任务管理、明确授权的 IDE 事件适配器、学习总结 |
| V0.7 | 长期记忆、角色性格与更丰富的自主行为 |

V0.4 完成后，语音层可以把“今天不想学习”“完成这道题了”“休息五分钟”等用户明确意图映射到已经稳定的命令，不需要重写计时与状态机。V0.4 不预先上传场景数据；未来即使接入 LLM，也需独立决定哪些上下文允许发送到云端。

---

**文档性质：** 本计划基于此前用户提供的项目报告、截图和已确认默认设置制定。实际仓库尚未独立审查，API 接口、文件拆分、性能预算和实现参数均为拟定设计；不能将本计划视为代码已经实现或测试已经通过的证据。
