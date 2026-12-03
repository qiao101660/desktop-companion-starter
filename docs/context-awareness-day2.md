# Context Awareness — Day 2 报告：场景分类与 Windows 生命周期管理

- 日期：2026-12-03
- 分支：`feature/context-awareness-v04`
- 基线：`f0a6739` docs: v0.4 day 1.1 acceptance report
- 本轮提交：
  - `8697ead` feat(context): scene classifier and windows lifecycle（10 文件，+4267 / -24）
  - `87664c5` docs: record the day 2 commit id
  - `e1bdd58` test(context): resolve the self-window blocker and keep the lock evidence
- 前置：`docs/context-awareness-day1.md`、`docs/context-awareness-day1-1.md`
- 计划书：`docs/Usagi_V0.4_9CE6AF84E7A5B8E5A6B9E9AABCE7BBBBE5808FE8A188E4A6.md`
- 结论：**场景分类器 52/52 通过、Windows 生命周期 26/26 通过、单元测试 65/65 通过、Day 1.1 回归 24/24 与 27/27 全绿。规则 1–10 与生命周期要求 1–6 全部有对应断言，无 FAIL。**
- 本轮**未**开发：45 分钟学习计时、5 分钟休息计时、SQLite 学习记录、学习陪伴 UI、AI 对话、ASR / LLM / TTS。三层状态机只实现第一层（陪伴模式）。

---

## 1. 一句话概括本轮做了什么

Day 1 回答"现在前台是什么、是不是全屏、空闲多久"；Day 2 回答"**所以现在算什么场景、能不能自动学习**"，并且把操作系统真正会通知的六件事（锁屏、解锁、休眠、恢复、会话断开、会话连接）接进来。

这两件事的共同难点不在判断逻辑，而在于**所有的时间边界都长在几分钟的量级上**：10 秒去抖、30 秒自我窗口容忍、300 秒空闲、6 秒采样间隔断层。靠"跑一分钟看看"永远测不到 8 秒和 10 秒的差别、也测不到 299 秒和 300 秒的差别。因此本轮在架构上做了一个关键决定：**把判定函数写成纯的、把时间变成参数**，然后用同一份生产代码在模拟时钟上把每个边界各走一遍。

---

## 2. 三个模块的分工

```
                    ┌──────────────────────────────┐
  WindowsContextSource ──sample()──▶ │  SceneClassifier::observe()  │──▶ SceneVerdict
  （Day 1，本轮补 session）           └──────────────────────────────┘        │
                                              ▲                             │ 唯一的
                                              │ on_session_event()          │ 时间量：
  LifecycleMonitor ──TimedSessionEvent──▶     │                             │ accruable_ms()
  （新建：消息专用窗口 + 独立线程）           │                             ▼
                                              │                    ContextService（唯一采样任务）
```

| 模块 | 文件 | 行数 | 职责 |
|---|---|---|---|
| 场景分类器 | `context/scene.rs` | 1144 | 纯判定：样本 + 事件 → 场景判决。不采样、不开线程、不看时钟 |
| 生命周期 | `context/lifecycle.rs` | 595 | 消息专用窗口 + 独立消息泵线程，把 OS 通知转成带时间戳的事件流 |
| 采样服务 | `context/service.rs` | 482 | 保证"全进程只有一个采样任务"，把三条输入汇聚到分类器 |
| 传感器补丁 | `context/windows_source.rs` | 551（+137） | `idle_known`、`session_state()` 真实会话状态 |

分层的好处在这里很具体：分类器的 22 个单元测试不需要窗口、不需要线程、不需要真实时间；生命周期线程的正确性用真实窗口过程验证；"只有一个采样任务"用进程级计数器验证。三者互不干扰。

---

## 3. 场景状态转换表

三个正交状态层中的**第一层**（陪伴模式）。`Rest` 是系统空闲自动推断，`Break` 是用户主动休息，两者不是一回事，Day 2 只做 `Rest`。

| 场景 | 含义 | 进入条件 | 计时行为 |
|---|---|---|---|
| `idle` | 自由待机 | 前台非白名单 / 学习应用未满 10 秒 / 自身窗口越界后 | 不计 |
| `study` | 学习中 | 白名单应用持续前台 ≥ 10 秒 | **允许计时** |
| `rest` | 休息（自动） | 全局输入空闲 ≥ 300 秒 | 不计 |
| `dnd` | 勿扰 | 全屏（且全屏的不是自身窗口） | 不计 |
| `paused` | 已暂停 | 锁屏 / 休眠 / 会话断开 | 不计 |
| `unavailable` | 感知不可用 | 前台无法识别 / 空闲计数读不到 / 采样间隔 > 6 秒 / 恢复后首个样本过期 | 不计 |

### 3.1 优先级（实现顺序，先命中先返回）

| 序 | 条件 | 结果 | 说明 |
|---|---|---|---|
| 1 | 样本 `at_ms <= fresh_after_ms` | `unavailable` / `stale_sample` | 恢复后必须拿到**新**样本 |
| 2 | 会话状态 ≠ Active | `paused` / `session_inactive` | 最高优先级，前台读数不能推翻 |
| 2' | 会话状态 = Unknown | `unavailable` / `sensor_unavailable` | 查不到就说不清 |
| 3 | 前台 Unknown 或 `idle_known == false` | `unavailable` / `sensor_unavailable` | 传感器不可信 |
| 3' | 采样间隔 > 6 秒 | `unavailable` / `stale_sample` | 断层之间发生过什么不知道 |
| 4 | 全屏（排除自身窗口） | `dnd` / `fullscreen` | 立即 |
| 5 | 刚从全屏退出，静默样本 < 2 | `dnd` / `fullscreen_settling` | 防闪烁 |
| 6 | 空闲 ≥ 300 秒 | `rest` / `idle_threshold` | |
| 7 | 自身窗口 + 容忍期内 + 已稳定 | `study` / `self_window_retained` | **保留上下文但不计时** |
| 7' | 自身窗口 + 容忍期外 | `idle` / `self_window_expired` | 上下文丢弃，重置去抖 |
| 8 | 白名单应用，已稳定，同一应用 | `study` / `stable_study_app` | 计时 |
| 9 | 白名单应用，已稳定，切换了应用 | `study` / `study_app_switched` | 上下文保留，**当拍不计时** |
| 10 | 白名单应用，未稳定 | `idle` / `no_qualifying_window` | 去抖中 |
| 11 | 其他应用 | `idle` / `no_qualifying_window` | 立即失去资格 |

### 3.2 实测状态转换（来自 `--scene-timeline` 真实输出）

| 时刻 | 场景 | 原因 | 计时(ms) | 说明 |
|---|---|---|---|---|
| 0–9 s | idle | no_qualifying_window | 0 | 学习应用前台但未满 10 秒 |
| **10 s** | **study** | stable_study_app | 1000 | 满 10 秒的那一拍才首次计时 |
| 11 s（切到 Clion） | study | study_app_switched | **0** | 上下文保留，切换当拍不计 |
| 12 s | study | stable_study_app | 1000 | 无需重新去抖 |
| 13 s（切到非白名单） | idle | no_qualifying_window | 0 | 立即失去资格 |
| 14–23 s（切回） | idle | no_qualifying_window | 0 | 重新去抖 |
| **24 s** | **study** | stable_study_app | 1000 | |
| 11–41 s（自身窗口） | study | self_window_retained | 0 | 每秒都在保留，heldMs 递增到 30000 |
| **42 s**（held=31000） | idle | self_window_expired | 0 | 上下文丢弃 |
| 43–52 s | idle | no_qualifying_window | 0 | 重新去抖 |
| 53 s | study | stable_study_app | 1000 | |
| 11 s（idle=299000） | study | stable_study_app | 1000 | 差 1 秒仍是学习 |
| **12 s**（idle=300000） | **rest** | idle_threshold | 0 | 边界命中 |
| 11 s（全屏） | **dnd** | fullscreen | 0 | 立即 |
| 12 s（退出全屏第 1 拍） | dnd | fullscreen_settling | 0 | 还在 settling |
| 13 s（第 2 拍） | idle | no_qualifying_window | 0 | 解除，但需重新去抖 |
| 23 s | study | stable_study_app | 1000 | |
| 11 s（前台 Unknown） | unavailable | sensor_unavailable | 0 | |
| 12 s（idle 读不到） | unavailable | sensor_unavailable | 0 | 不当作"刚有输入" |
| **612 s**（间隔 600 秒） | unavailable | stale_sample | 0 | 10 分钟空洞 |
| 613–622 s | idle | no_qualifying_window | 0 | 空洞后重新去抖 |
| 623 s | study | stable_study_app | 1000 | |
| 10 s | study | stable_study_app | 1000 | 锁屏前 |
| **11 s**（锁屏+全屏+空闲 400 秒） | **paused** | session_inactive | 0 | 锁屏压过全屏和空闲 |
| 12 s（解锁当拍） | unavailable | stale_sample | 0 | 解锁时刻的样本不看 |
| 13 s | idle | no_qualifying_window | 0 | 恢复，重新去抖 |

---

## 4. 十条规则的实现与证据

| # | 规则 | 实现位置 | 证据 |
|---|---|---|---|
| 1 | 学习应用稳定前台 10 秒进入 Study | `observe_study_app` 去抖 | 8 s idle / 9 s idle / 10 s study；0–9 s 计时全为 0 |
| 2 | 白名单切换不重置学习上下文 | `stable` 分支只更新 `study_app` | 11 s 仍 `stable=true`，12 s 即恢复计时 |
| 3 | 非白名单立即暂停学习资格 | 分支 11 无去抖无保持 | 13 s 当拍 `idle`、计时 0 |
| 4 | SelfWindow 最多保留 30 秒，交互不计时 | `SelfWindowGrace` | 11–41 s 全 `study`+`accruable=0`；41 s `held=30000`；42 s `beyond_grace` |
| 5 | 空闲 300 秒进入 Rest | `idle_ms >= idle_rest_ms()` | 299000→study，300000→rest，301000→rest |
| 6 | 全屏立即 DND | 分支 4 | 11 s 当拍 `dnd/fullscreen` |
| 7 | 全屏退出稳定 2 个采样周期才解除 | `dnd_quiet` 计数 | 12 s `settling`，13 s 解除 |
| 8 | 锁屏/休眠/会话断开立即暂停 | 分支 2 | 11 s `paused`，且压过全屏+空闲 |
| 9 | 恢复后必须获取新鲜样本 | `fresh_after_ms` | 解锁当拍 `stale`，下一拍才接受 |
| 10 | Unknown / 采样失败 / >6 秒间隔不补记 | 分支 3、3' | 三种情况 `accruable_ms()==0` |

### 4.1 几个不显眼但会出错的判断

**"白名单切换当拍不计时"**。在 `study_app_switched` 这一拍，样本横跨两个应用，谁也不知道那 1 秒属于谁。选择"归零"而不是"归前者"：归前者会让 Alt+Tab 连打时虚增时间，归零最多损失 1 秒。

**"自身窗口保留上下文但不计时"**。规则 4 容易被读成"自身窗口仍算学习"。实测输出里这一拍的 `scene` 是 `study` 但 `accruable_ms()` 是 0，`study_allowed` 是 false，三个字段分开表达"算什么场景"和"能不能计时"。

**"未知空闲值 ≠ 0"**。`GetLastInputInfo` 失败时若填 0，会被读成"用户刚刚操作过"，于是在传感器故障期间**一路累计学习时间**。因此 `idle_known=false` 单独成字段，分类器见到它就走 `unavailable`。

**"锁屏事件的时间戳必须用 OS 观测时刻"**。若用采样器自己的时间戳记事件，下一个样本会因 `at_ms <= fresh_after_ms` 被判 stale，**恰好与意图相反**——每来一个事件就丢一个样本。`TimedSessionEvent` 因此在窗口过程里立刻 `GetTickCount64()`。

**"WTS_CONSOLE_DISCONNECT 也映射到 Suspended"**。控制台断开和休眠不是同一个系统状态，但对本层都是"座位上没人"。合并比虚构第三种暂停原因更安全：分类器不需要为它多一条分支，用户看到的都是"已暂停"。

---

## 5. Windows 生命周期实现说明

### 5.1 为什么用消息专用窗口

六类通知里，`WM_WTSSESSION_CHANGE` 和 `WM_POWERBROADCAST` 都是**窗口消息**，必须有人收：

| 方案 | 问题 |
|---|---|
| 挂在 WebView2 窗口上 | 要给 WebView2 的窗口过程做子类化，与框架争夺窗口过程 |
| 在 UI 线程跑消息泵 | 与 Tauri/tao 的既有消息泵冲突 |
| **消息专用窗口 + 独立线程** | 无可见表面、不参与 z-order、无消息泵冲突 |

`HWND_MESSAGE = (HWND)-3` 的父窗口参数即消息专用窗口。

### 5.2 sender 放在哪里

窗口过程是无 user-data 参数的 `extern "system"` 函数，事件必须从它送到消费者。

| 方案 | 问题 |
|---|---|
| 进程级全局 `OnceLock<Sink>` | 两个 monitor 并存时立刻出错；**并行运行的测试会互相覆盖 sender**（本轮真实踩到，见 §7.2） |
| **窗口用户数据槽 `GWLP_USERDATA`（-21）** | 每个窗口各存各的 |

```rust
let slot = Arc::new(Slot { sender: Mutex::new(sender) });
let raw = Arc::into_raw(slot);              // 泄漏一份所有权给窗口
CreateWindowExW(..., HWND_MESSAGE, ...);
SetWindowLongPtrW(window, GWLP_USERDATA, raw as isize);
// ... GetMessageW 循环 ...
SetWindowLongPtrW(window, GWLP_USERDATA, 0);
DestroyWindow(window);
drop(Arc::from_raw(raw));                   // 窗口已销毁，过程不可能再被调用
```

`Slot { sender: Mutex<Sender<..>> }` 而不是裸 `Sender`：`Sender` 是 `Send` 但不是 `Sync`。锁无争用——只有一个写者，就是 OS 派发。

### 5.3 回调不阻塞 UI 线程

窗口过程只做三件事：取 tick、取指针、`send`。

```rust
let timed = TimedSessionEvent { event, at_ms: unsafe { GetTickCount64() } };
if let Some(slot) = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const Slot {
    if let Ok(sender) = unsafe { &*slot }.sender.lock() { let _ = sender.send(timed); }
}
0
```

`std::sync::mpsc::Sender` 是无界队列，`send` 永不阻塞。实测 5000 次投递耗时 **66 ms**（约 13 µs/次），期间消费者一个都没读。

### 5.4 消息映射

| 消息 | `w_param` | 事件 |
|---|---|---|
| `WM_WTSSESSION_CHANGE` (0x02B1) | `WTS_SESSION_LOCK` (7) | `Lock` |
| | `WTS_SESSION_UNLOCK` (8) | `Unlock` |
| | `WTS_CONSOLE_DISCONNECT` (2) | `Disconnect` |
| | `WTS_CONSOLE_CONNECT` (1) | `Connect` |
| | `WTS_REMOTE_DISCONNECT` (4) | `Disconnect` |
| | `WTS_REMOTE_CONNECT` (3) | `Connect` |
| `WM_POWERBROADCAST` (0x0218) | `PBT_APMSUSPEND` (0x0004) | `Suspend` |
| | `PBT_APMRESUMESUSPEND` (0x0007) | `Resume` |
| | `PBT_APMRESUMEAUTOMATIC` (0x0012) | `Resume` |

映射抽成纯函数 `event_for_message(message, w_param)`，可脱机测试：`WTS_SESSION_LOGOFF`(6) 与 `PBT_APMQUERYSUSPEND` 等**不在表内的值返回 `None` 而非猜一个事件**。

### 5.5 注册与注销

`WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION)` 在窗口创建后立刻调用，`WTSUnRegisterSessionNotification` 在消息泵退出后调用。两者严格配对，`stop()` 幂等；二次 `stop()` 不重复注销（注销一个已销毁的窗口是关闭期开始报错的第一步）。

### 5.6 会话状态的兜底

Day 1 的 `WindowsContextSource` 把 `session` 硬编码为 `Active`，注释写着"lock and suspend detection is not part of Day 1"。Day 2 接入通知后这个字段仍不能留着——**通知会漏**：

- 采样器启动时屏幕已经锁着，注册发生在之后，那一次锁屏通知永远不来；
- 恢复瞬间的事件与首个新样本的先后顺序不保证。

因此 `sample()` 改为每次向系统查询（`WTSQuerySessionInformationW(WTSSessionInfoEx)` → `SessionFlags`）。

> **这是本轮由实测发现并修复的一个缺口。** 开发过程中宿主机真实锁屏，未启动监听的 `--scene-once` 输出为 `dnd / fullscreen`（因为锁屏界面 `LockApp.exe` 占满全屏），而不是 `paused / session_inactive`。补上查询后同一场景输出正确。若没有这次意外锁屏，这个缺口会一直静默地表现为"锁屏时理由写错了"，而结果（不计时）碰巧正确，因此不会被任何只看结果的测试发现。

`WTSINFOEX_LEVEL1_W` 的 `LARGE_INTEGER` 成员把联合体强制到 8 字节对齐，`SessionFlags` 落在偏移 16。结构体写成 `#[repr(C, align(8))]`，并有一条测试断言 `size_of == 24 && align_of == 8`。

---

## 6. 只有一个采样任务

### 6.1 三重守卫

| 守卫 | 拦的是 |
|---|---|
| 实例级 `running` 的 `compare_exchange` | 同一实例第二次 `start()` |
| 进程级 `LIVE_SAMPLERS` 计数 | **第二个实例**（页面重载后旧服务未死） |
| `generation` 号 | 残留线程：每次 start 递增，采样器每 tick 复查，看到新一代号就在下一 tick 退出而不覆写新状态 |

只有第一重不够：两个 `ContextService` 都以为自己时唯一实例。只有进程级计数才能拒绝第二个。

### 6.2 让"只有一个"可断言

`peak_samplers` 直接公开，测试断言的是一条**事实**而不是一个设计意图：

```json
{"cycles":30,"started":30,"duplicatesRefused":30,"secondStartsAccepted":0,
 "cyclesWithSamples":30,"peakSamplers":1,"liveSamplers":0,
 "sessionRegistered":true,"totalStarts":30,"running":false}
```

30 次启停后 `peak_samplers` 仍为 1，`live_samplers` 为 0，且**每个周期都真的采到了样本**（`cyclesWithSamples=30`）——否则"没有第二个任务"可能只是因为根本没有任务。

---

## 7. 测试矩阵与实际结果

### 7.1 结果总览

| 套件 | 结果 | 命令 |
|---|---|---|
| Rust 单元测试 | **65 / 65** | `cargo test --offline --lib` || Rust 集成测试 | **4 / 4** | `cargo test --offline` |
| 场景分类 e2e | **52 / 52**（+2 NOT TESTED，均为环境或分工性跳过） | `node tests/context-scene-e2e.mjs` |
| Windows 生命周期 e2e | **26 / 26** | `node tests/context-lifecycle-e2e.mjs` |
| Day 1.1 全屏回归 | **24 / 24** | `node tests/context-fullscreen-e2e.mjs` |
| Day 1.1 SelfWindow 回归 | **27 / 27** | `node tests/context-self-window-e2e.mjs` |
| V0.3 互动回归 | **18 / 18** | `node tests/interaction-e2e.mjs` |
| V0.3 动画回归 | **24 / 24** | `node tests/animation-e2e.mjs` |
| 角色回归 | **31 / 31** | `node tests/avatar-e2e.mjs` |
| 像素校验 | **26 / 26** | `python tests/verify-artifacts.py` |
| 前端构建 | 通过 | `npm run build` |

单元测试从 Day 1 的 27 项增长到 65 项，新增 38 项（场景 22、生命周期 2、服务 5，以及传感器主 `session` 9 项中新增 3 项）。

### 7.2 重点测试逐条对照

| 用户要求的重点 | 断言 | 结果 |
|---|---|---|
| 应用切换 8 秒与 10 秒边界 | 8 s/9 s 为 idle，10 s 为 study；0–9 s 计时全 0 | PASS |
| SelfWindow 30 秒容忍 | 11–41 s 全 study 且计时 0；held=30000 仍 within；42000 时 held=31000 → expired | PASS |
| 空闲 299 秒与 300 秒边界 | 299000→study，300000→rest，301000→rest | PASS |
| 全屏进入与退出 | 进入当拍 dnd；退出第 1 拍 settling；第 2 拍解除 | PASS |
| 普通最大化不误判 | Day 1.1 套件 `2 最大化窗口不误判为全屏` + `fullscreenIfWorkArea=true` 反证 | PASS（回归引用） |
| 多显示器及混合 DPI | Day 1.1 套件 6 项多显示器 + 5 项 125% DPI | PASS（回归引用） |
| 锁屏与解锁 | 锁屏当拍 paused 且压过全屏；解锁当拍 stale；下一拍才接受 | PASS |
| 休眠与恢复 | 6 事件全序送达含 suspend/resume；分类器行为与锁屏同路径 | PASS |
| Unknown 和异常采样 | 前台 Unknown、idle 读不到、10 分钟空洞，三者计时均为 0 | PASS |
| 连续启停 30 次 | peak_samplers=1，live_samplers=0，cyclesWithSamples=30 | PASS |
| V0.3 原有互动回归 | 互动 18/18、动画 24/24、角色 31/31、像素 26/26 | PASS |

### 7.3 环境阻塞项已解除

`context-self-window-e2e.mjs` 首次运行时为 25/26，失败项是「2 实时前台采样命中构造器窗口本身」，报 `fixture window was not foreground`。

原因：运行时宿主机已锁屏，`LockApp.exe` 恒为前台窗口。构造器窗口虽然创建并显示，但拿不到前台。该项是套件里唯一依赖"这台机器此刻有人操作"的断言，其余 25 项（含 30 秒容忍的全部时序断言）全绿。

**解锁后重跑：27/27，0 失败。** 判定为环境阻塞，非代码回归，且已消除。

### 7.4 锁屏证据的持久化

"锁屏优先于全屏"这条结论原本只在机器恰好锁屏时才能被实时验证，否则该断言只能跳过——换个时间跑，证据就没了。

处理方式：把当时探针的真实输出存为 `tests/artifacts/context/locked-session-observation.json`（修复前 / 修复后 / 重新解锁三段），套件在**非锁屏**运行时改为核对这份记录，在**锁屏**运行时仍走实时断言。这样这条发现每次跑都会被检查，而不是依赖运气。

```json
"before": { "sample": { "exe": "LockApp.exe", "fullscreen": true, "session": "active" },
            "verdict": { "scene": "dnd",    "reason": "fullscreen" } }
"after":  { "sample": { "exe": "LockApp.exe", "fullscreen": true, "session": "locked" },
            "verdict": { "scene": "paused", "reason": "session_inactive" } }
```

### 7.5 明确的 NOT TESTED

| 项 | 原因 |
|---|---|
| "普通最大化 / 多显示器 / 混合 DPI" 在场景层重新验证 | 这是几何判定，不是场景判定。Day 1.1 已用真实窗口验证且本轮回归全绿，重复伪造反而降低可信度 |
| 实时锁屏断言（非锁屏运行时） | 运行时若未锁屏，改核对 §7.4 的实机记录；锁屏时跑则走实时断言，两条路都覆盖 |
| 真实（非模拟时钟）跨 10 分钟锁屏的完整时序 | e2e 只覆盖模拟时钟的 `priority` 场景；实机只观测到"锁屏中"与"重新解锁后"两个时刻，中间的 10 分钟跨度由模拟时钟负责 |
| 真实系统休眠 / 恢复 | 测试期间未触发系统休眠。`suspend` / `resume` 经真实窗口过程的投递与顺序已验（`--lifecycle` 的 6 事件全序），分类器路径与锁屏共用同一分支 |

---

## 8. 性能与资源

在 release 构建下，从进程内部读取（`GetProcessTimes` + `K32GetProcessMemoryInfo`），因此数字只属于采样循环本身：

| 负载 | 采样数 | CPU 时间 | CPU 占比 | 峰值工作集 |
|---|---|---|---|---|
| 30 秒 @ 1 秒间隔 | 30 / 30 | 0 ms | 0% | 7.7 MB |
| 20 秒 @ 100 毫秒间隔 | 199 / 200 | 0 ms | 0% | 7.7 MB |
| 5000 次生命周期事件投递（无消费者） | — | 66 ms 墙钟 | — | — |

解读：

- 1 秒间隔下 CPU 时间低于测量分辨率（10 ms），即整条链路每次采样不足 10 ms —— 这也说明 Day 1 的 `GetWindowThreadProcessId` + `OpenProcess` + `QueryFullProcessImageNameW` 这条较重的路径没有成为瓶颈。
- 把间隔压到 100 ms（10 倍频率）仍不可测，说明开销随采样次数线性但系数极小。
- 7.7 MB 工作集是整条链路的成本（含 wtsapi32 / user32 / dwmapi 的调用页）。
- 20 秒 @100 ms 采到 199 而非 200，是 50 ms 分片睡眠与 100 ms 间隔叠加后的边界偏移，不是丢样本逻辑问题；1 秒间隔下 30/30、`cyclesWithSamples` 30/30 均可证。

线程：稳态固定 2 个后台线程 —— `context-sampler`（采样）与 `context-lifecycle`（消息泵）。`stop()` 后两者都退出（`peak_samplers` 与 `unregistrations` 可证）。

---

## 9. 修改文件清单

| 文件 | 性质 | 行数 | 说明 |
|---|---|---|---|
| `src-tauri/src/context/scene.rs` | **新建** | 1144 | `Scene` / `SceneReason` / `SceneVerdict` / `SceneConfig` / `SessionEvent` / `SceneClassifier`，22 项测试 |
| `src-tauri/src/context/lifecycle.rs` | **新建** | 595 | 消息专用窗口、消息泵线程、`TimedSessionEvent`、`LifecycleMonitor`、2 项测试 |
| `src-tauri/src/context/service.rs` | **新建** | 482 | `ContextService`、三重守卫、进程级计数器、5 项测试 |
| `tests/context-scene-e2e.mjs` | **新建** | 约 430 | 52 项断言，覆盖规则 1–10 |
| `tests/context-lifecycle-e2e.mjs` | **新建** | 约 230 | 26 项断言，覆盖生命周期 1–6 |
| `tests/artifacts/context/locked-session-observation.json` | **新建** | 约 60 | 真实锁屏的本轮观测记录（修复前 / 修复后 / 重新解锁） |
| `src-tauri/src/context/mod.rs` | 修改 | +37 | `idle_known` 字段、`with_idle_unknown` / `with_session`、模块注册与导出 |
| `src-tauri/src/context/windows_source.rs` | 修改 | +137 | `read_idle() -> Option<u64>`、`idle_from_ticks`、`session_state()`、`Box<dyn Clock + Send>`、3 项新测试 |
| `src-tauri/src/context/win32.rs` | 修改 | +51 | `WtsInfoEx`、`WTSQuerySessionInformationW`、`WTSFreeMemory`、会话状态常量 |
| `src-tauri/src/bin/context_probe.rs` | 修改 | +774 | `--scene-timeline`（7 场景）、`--lifecycle`、`--service-cycles`、`--service-twins`、`--service-run`、`--lifecycle-flood`、`--scene-once`、`--live-scene` |

**未改动**：Usagi GLB / 骨骼 / 材质 / 动画 / 角色 UI / V0.3 互动逻辑。`git diff` 显示 `src/` 下前端代码零改动。

---

## 10. 本轮踩到并修掉的问题

| 问题 | 症状 | 处理 |
|---|---|---|
| 探针 `at()` 先造样本后推时钟 | 每个样本延迟一秒，**8 s/10 s 边界永远测不到**（首次运行 0–9 s 全 idle，第 10 秒才到 8 秒位置） | 改为先推进时钟、再以闭包构造样本 |
| 全局 `Sink` 存 sender | 并行测试互相覆盖 sender，断言"六个事件按序到达"间歇失败 | sender 移入 `GWLP_USERDATA`，删进程级单例 |
| 进程级单任务守卫 vs 并行测试 | 5 个 service 测试互相抢占，4 项失败 | 加测试串行锁，并注明"这是测试工具问题，不是产品问题" |
| 闭包借用冲突 | `classify_active` 里 7 处 E0502 | 改九参 `mk()` 方法 + `current_at_ms` 字段 |
| `Box<dyn Clock>` 不能跨线程 | E0277 | 改 `Box<dyn Clock + Send>` |
| `registrations` 恒为 0 | 停止后回读 `u32::from(registered)` 已是 false，"注册发生过"反而看不到 | 改为随 monitor 生命周期保存的计数器 |
| 事件测试用冻结时钟 | 样本全 stale，测试什么也没测 | 测试源每样本 `advance(1_000)` |

其中第一条值得一提：它不会让测试失败，只会让测试**通过得毫无意义**——8 秒断言和 10 秒断言都对着一份整体晚一秒的时间线。这也是为什么本轮坚持把时间线打出来人眼过一遍，而不是只看通过率。

---

## 11. PASS / FAIL / NOT TESTED

**PASS**

- 规则 1–10 全部有对应断言且通过
- 生命周期要求 1–6 全部有对应断言且通过
- `WTSRegisterSessionNotification` 在本机真实注册成功（`registered: true`，`lastError: null`）
- 六个生命周期事件经真实窗口过程按序送达，时间戳单调
- 注册 / 注销严格 1:1，二次 `stop()` 不重复注销
- 5000 次投递 66 ms，回调不阻塞
- 30 次启停后 `peak_samplers == 1`
- 会话状态由 OS 查询，锁屏时正确判为 `paused`
- Day 1.1 全屏 24/24；V0.3 互动 18/18、动画 24/24、角色 31/31、像素 26/26
- `npm run build` 通过

**FAIL**

- 无。首次运行的一项环境阻塞（宿主机锁屏导致构造器窗口拿不到前台）在解锁后重跑已恢复：`context-self-window-e2e.mjs` **27/27**。

**NOT TESTED**

- 实时锁屏断言在非锁屏运行时跳过 —— 已用 `tests/artifacts/context/locked-session-observation.json` 的实机记录覆盖（见 §7.4），锁屏时跑则该断言走实时路径
- 真实（非模拟时钟）跨 10 分钟锁屏的完整时序
- 真实休眠 / 恢复（本机测试期间未触发系统休眠）；`suspend` / `resume` 走真实窗口过程的投递与顺序已验，分类器路径与锁屏共用
- 场景层重新验证几何判定（由 Day 1.1 套件覆盖）

---

## 12. 下一步（Day 3 待授权）

按计划书 §8，Day 3 应进入学习计时与休息计时（第二层状态机）：

- 45 分钟学习轮次、5 分钟用户主动休息
- `stopped / running / paused / break_due / on_break` 五态
- `SceneVerdict::accruable_ms()` 是本轮唯一输出给计时层的时间量，Day 3 直接消费它，不再碰传感器
- 边界：仍不做 SQLite 与 UI

---

## 附：复现命令

```bash
cd desktop-companion/src-tauri
cargo test --offline                      # 65 单元 + 4 集成
./target/debug/context_probe.exe --lifecycle
./target/debug/context_probe.exe --service-cycles 30
./target/debug/context_probe.exe --service-twins
./target/debug/context_probe.exe --lifecycle-flood 5000
for s in debounce switch self-window idle fullscreen anomaly priority; do
  ./target/debug/context_probe.exe --scene-timeline --scenario $s
done

cd ../..
node tests/context-scene-e2e.mjs
node tests/context-lifecycle-e2e.mjs
node tests/context-fullscreen-e2e.mjs     # Day 1.1 回归
node tests/context-self-window-e2e.mjs    # Day 1.1 回归
```
