# Context Awareness — Day 3 报告：学习计时引擎

- 日期：2026-12-03
- 分支：`feature/context-awareness-v04`
- 基线：`b8bbac2` docs: list all three day 2 commits
- 本轮提交：
  - `802478b` feat(context): study timer with five states and simulated-clock tests（5 文件，+2480 / -6）
  - `211ea65` docs: day 3 study timer acceptance report
  - `f6b57d3` fix(context): report foreground stability so the restart gate can tell leaving from arriving（6 文件，+1681 / -57）
  - `b43a407` docs: day 3 restart gate architecture fix（本报告，+183 / -18）
- 前置：`docs/context-awareness-day1.md`、`docs/context-awareness-day1-1.md`、`docs/context-awareness-day2.md`
- 计划书：`docs/Usagi_V0.4_9CE6AF84E7A5B8E5A6B9E9AABCE7BBBBE5808FE8A188E4A6.md`
- 结论：**学习计时引擎 79/79 通过、单元测试 119/119 通过、Day 2 场景回归 52/52、Day 1.1 回归 24/24 与 27/27、V0.3 回归 18/18 · 24/24 · 31/31 与产物 26/26 全部保持全绿，无 FAIL。三个环境测试项仍为 `NOT TESTED`，未改为 PASS。**
- 两次修正（均已合入 `f6b57d3`）：
  1. **Manual Finish Restart Gate**——严格按计划书 §5.4 落地：手动结束后同一学习应用持续前台时，无限期保持 `stopped`。
  2. **`ForegroundStability`**——把"前台有多确定"从 `SceneClassifier` 上报，替代上一版在 tracker 里靠样本计数去猜的做法。
- 本轮**未**开发：SQLite 学习记录、学习陪伴 UI、AI 对话、ASR / LLM / TTS。三层状态机仍只到第二层（场景 → 计时），陪伴模式的状态未落地为界面。

---

## 1. 一句话概括本轮做了什么

Day 2 的产出是"现在这个样本值多少毫秒"（`accruable_ms()`），Day 3 回答"**把这些毫秒加起来之后，现在第几分钟、该不该提醒休息**"。

困难仍然不在判断逻辑，而在**边界都在四十五分钟的量级上**：45:00 提醒、5 分钟稍后提醒、5 分钟休息、300 秒空闲、6 秒采样断层。靠"跑一遍看看"永远测不到 44:58 和 45:00 的差别，也测不到"提醒只出现一次"和"稍后提醒按学习时间而不是墙钟计算"这两件很容易写错的事。

因此本轮的结构性决定是：**计时层是一个纯 reducer**。所有输入（时间戳、可计入毫秒、场景、是否可信）都显式传入，它自己不查前台窗口、不查进程 PID、不查空闲时间、不查全屏、不查锁屏。这样 45 分钟的边界可以在微秒级走完，而走的是**生产代码本身**，不是一份测试用的副本。

---

## 2. 三层数据流

```
  WindowsContextSource ──sample()──▶ ┌─────────────────────┐
                                     │  SceneClassifier    │──▶ SceneVerdict
  LifecycleMonitor ──event──────▶    │  （Day 2）          │        │
                                     └─────────────────────┘        │ 唯一的
                                                                     │ 时间量：
                                     ┌─────────────────────┐        │ accruable_ms()
                                     │  StudyTracker       │◀───────┘
                                     │  （Day 3，纯 reducer）│
                                     └─────────────────────┘
                                                │
                                                ├──▶ TrackerSnapshot（UI 读）
                                                └──▶ TimerCue（提醒一次）

                    ContextService（唯一采样任务）把上面这条线串起来
```

| 模块 | 文件 | 行数 | 职责 |
|---|---|---|---|
| 学习计时器 | `context/tracker.rs` | 1900 | 纯 reducer：输入 `TrackerInput`，输出 `TrackerSnapshot` + 可选 `TimerCue` |
| 采样服务 | `context/service.rs` | 710 | 把 verdict 喂给 tracker，发布快照，转发命令与提醒 |
| 探针 | `bin/context_probe.rs` | 1620 | `--track-timeline` 九个边界、`--restart-gate-timeline` 九个闸门场景 |
| 验收脚本 | `tests/context-timer-e2e.mjs` | 715 | 79 项断言，全部读探针的真实输出 |

**接口约束是这一层的核心**：`StudyTracker::observe` 只接受 `TrackerInput`，而 `TrackerInput` 由 `SceneVerdict` 转换而来，字段只有六个——`at_ms`、`accruable_ms`、`scene`、`reason`、`gap_trusted`、`foreground_stability`。tracker 拿不到 `ContextSample`，所以**物理上无法**重新查询前台窗口或空闲时间。这不是约定，是类型系统的保证。

---

## 3. 五态转换表

只有五个状态，因为 `rest / dnd / leisure` 属于"陪伴模式"，不属于"计时的轮次"。一条被环境挡住的轮次是 `paused` + 一个原因，不是第六个状态——否则每加一条环境规则就要加一个状态，每个消费者都要改。

| 状态 | 含义 | 进入条件 | 接受学习信用 |
|---|---|---|---|
| `stopped` | 无进行中的轮次 | 初始 / 手动结束 / 休息结束 / 跳过休息 | 否（但会经 `ensure_round` 开新轮） |
| `running` | 学习中 | 打开轮次后获得有效信用 | **是** |
| `paused` | 已暂停 | 环境不合格 / 手动暂停 / 锁屏 / 休眠 / 全屏勿扰 / 感知不可用 | 否 |
| `break_due` | 已达目标，待决定 | 有效累计达到 45:00 | **是**（见 §4） |
| `on_break` | 休息中 | 用户明确接受休息 | 否 |

转换的实际观测（来自 `--track-timeline`）：

| 场景 | 观测到的状态序列 | 说明 |
|---|---|---|
| `boundary` | `stopped → running → break_due` | 45:00 的样本上进入 `break_due` |
| `snooze` | `stopped → running → break_due → running → break_due` | 稍后提醒后回到 `running`，到 50:00 再进 `break_due` |
| `break` | `stopped → running → break_due → on_break → stopped` | 休息结束后关闭轮次 |
| `pause` | `stopped → running → paused → running` | 手动暂停，只有显式恢复才解除 |
| `switch` | `stopped → running → paused → running` | 环境暂停，自动解除 |
| `self-window` | `stopped → running → paused → running` | 20 秒时仍 `running`，31 秒时转 `paused` |
| `idle` | `stopped → running → paused` | 299 秒仍 `running`，300 秒转 `paused` |
| `gap` | `stopped → running → paused → running` | 断层后重新去抖 |
| `finish` | `stopped → running → stopped`（并保持） | 结束后闩锁关闭，IDE 持续前台不再开轮，见 §12.1 |

同一批场景在两层同时观测（`--restart-gate-timeline` 只打印状态转换，不打印每一拍）：

| 场景 | `gate` | 开轮 | 说明 |
|---|---|---|---|
| `manual-finish` | `awaiting_departure` 一次，30 分钟内不再变化 | 否 | IDE 全程前台，闩锁一直关着 |
| `stable-other` | `awaiting_departure` → `open`（01:11） | 是 | 其他应用满 10 秒才算离开 |
| `quick-return` | 全程 `awaiting_departure` | 否 | 离开 9 秒，从未出现过 `stable_other` |
| `stable-return` | `awaiting_departure` → `open`（01:41） | 是 | 离开够久 + 返回后重新去抖 |
| `self-window` | 全程 `awaiting_departure` | 否 | `self_window_retained` → `self_window_expired` 都不算离开 |
| `unknown` | 全程 `awaiting_departure` | 否 | 读不到前台不等于离开 |
| `fullscreen` | 全程 `awaiting_departure` | 否 | 全屏是 `candidate_other`，不算离开 |
| `manual-start` | `awaiting_departure` → `open` | 是 | 唯一不依赖感知的出路 |
| `app-switch` | 全程 `awaiting_departure` | 否 | IDE ↔ 编辑器都是学习应用 |

---

## 4. 两条容易写错、本轮踩到的规则

### 4.1 `break_due` 必须继续接受学习信用

直觉上"到 45 分钟就该休息了，不该再计时"。但稍后提醒的语义是"**从现在起，再学 5 分钟就提醒**"，阈值是 `当前有效累计 + 5 分钟`。如果 `break_due` 不再累计，这个阈值永远到不了，稍后提醒就是死代码。

所以 `TimerState::accepts_study_credit()` 返回 `Running | BreakDue`。验收里对应两项：

- `3 break_due 之后继续学习的 2 分钟仍然累计（2 820 000 ms）`
- `4 学生效时间达到 3 000 000 ms 的那一刻才提醒`

### 4.2 环境暂停必须在"计入信用"之前解除

第一版的顺序是：先按 `accepts_study_credit()` 记信用，再处理暂停/恢复。结果每次恢复**恰好少 1 秒**——因为结束暂停的那一拍，`state` 还是 `Paused`（`accepts_study_credit()` 为假），信用被丢掉；紧接着同一个函数把它翻成 `Running`，但那一拍已经过去了。

调试时逐拍打印看到的证据：

```
step=11 scene=Study stable=true allowed=true gap=1000 accruable=1000 total=120000 state=Running
                                       ↑ 这一拍的 1000 ms 丢了          ↑ 到这一拍才变
```

修复是把"解除环境暂停"提到计入之前。这条修正让 `a_non_study_application_pauses_without_ending_the_round`、`a_gap_longer_than_six_seconds_is_not_credited`、`an_environmental_pause_lifts_on_its_own` 三项同时转绿，也说明它不是测试写法问题而是真实缺陷。

---

## 5. 六种暂停原因

`paused` 必须保留原因，而且**环境暂停与手动暂停不能混为一谈**：

| 原因 | 触发 | 是否自动解除 | 本轮验证方式 |
|---|---|---|---|
| `context_ineligible` | 前台非白名单 / 空闲 ≥ 300 秒 / 自身窗口越界 | 是 | 计时验收 `switch`、`idle`、`self-window` |
| `manual_pause` | 用户点暂停 | **否**，只能由 `Resume` 解除 | 计时验收 `pause` |
| `session_locked` | 锁屏 | 是 | 单元测试（注入事件） |
| `system_suspended` | 休眠 | 是 | 单元测试（注入事件） |
| `fullscreen_dnd` | 全屏勿扰 | 是 | 单元测试（注入事件） |
| `unavailable` | 前台无法识别 / 空转读数缺失 / 样本过期 | 是 | 计时验收 `gap` |

规则由 `PauseReason::clears_automatically()` 表达，返回 `!matches!(self, Self::ManualPause)`——只有手动暂停不能自动解除。单元测试 `every_pause_reason_but_the_manual_one_clears_itself` 逐条断言。

`manual_pause` 还**优先于**环境原因：`a_manual_pause_outranks_an_environmental_one` 断言先手动暂停、再让环境变坏又变好，`pause_reason` 始终是 `ManualPause`。

---

## 6. 提醒去重：一个机制，不是一堆判断

"每个阈值只提醒一次"容易被写成比较 `state` 或比较时间，然后留下边角漏洞。本轮只有一个机制：

> `next_reminder_at_focus_ms` 在提醒抛出的那一拍被清为 `None`，而整个模块里**只有 `SnoozeBreak`** 会重新设置它。

于是"没有第二条提醒"不需要断言——因为**不存在**能在未重新武装的情况下抛出第二条提醒的代码路径。验收里的 `2 提醒抛出后下一阈值被清空，不会在同一阈值重复提醒` 是对这条不变量的直接观察。

忽略提醒（`DismissBreak`）后本轮彻底安静：`reminders_dismissed` 置位，`maybe_raise_reminder` 直接返回 `None`。对应测试 `dismissing_keeps_the_round_quiet`：忽略后再学 60 分钟，提醒数仍是 1。

---

## 7. 休息计时

与学习计时用**不同的时钟来源**，这是刻意的：

| | 学习计时 | 休息计时 |
|---|---|---|
| 时间来源 | `accruable_ms()`（有效学习时间） | `at_ms - previous`（墙钟） |
| 是否要求输入 | 是（去抖 + 空闲判定） | **否**，用户在休息 |
| 冻结条件 | 场景不合格即停 | 锁屏 / 休眠 / 会话断开 / 手动暂停 / 断层 |
| 全屏勿扰 | 暂停计时 | **不冻结**，只抑制通知 |

`FullscreenDnd` 刻意不在冻结列表里：勿扰抑制的是通知，不是休息本身。在全屏时结束的休息仍然结束，只是气泡等着——这条写在 `tick_break` 的注释里，并有测试 `a_locked_session_freezes_the_break_rather_than_spending_it` 覆盖锁屏这一侧。

---

## 8. 测试矩阵与实际结果

### 8.1 用户列出的九项，逐项对账

| # | 要求 | 断言位置 | 实际值 | 结果 |
|---|---|---|---|---|
| 1 | 44:58 到 45:00 边界 | 计时验收 `1`×3；单元 `the_reminder_fires_on_the_sample_that_crosses_45_minutes` | 44:59 = 2 699 000 ms 不提醒；45:00 = 2 700 000 ms 提醒 | PASS |
| 2 | 45:00 只触发一次提醒 | 计时验收 `2`×4 | 提醒数 1，id = `round-1#reminder-1` | PASS |
| 3 | `break_due` 后继续学习 2 分钟 | 计时验收 `3`×3 | 2 700 000 → 2 820 000 ms | PASS |
| 4 | 稍后提醒 5 分钟有效学习 | 计时验收 `4`×6 | 阈值 3 000 000，墙钟走 10 分钟不动，学满时才提醒 | PASS |
| 5 | 切换应用期间不累计 | 计时验收 `5`×5；单元 `switching_applications_does_not_credit_the_switch_second` | 110 000 → 110 000 → 111 000 | PASS |
| 6 | SelfWindow 期间不累计 | 计时验收 `6`×6；单元 `our_own_window_credits_nothing_but_keeps_the_round` | 40 秒自身窗口，累计 0 增长 | PASS |
| 7 | Unknown 期间不累计 | 计时验收 `7`；单元 `an_unknown_foreground_credits_nothing` | 暂停，原因 `unavailable` | PASS |
| 8 | 空闲达 300 秒后暂停 | 计时验收 `8`×4；单元 `idle_at_the_rest_threshold_pauses_the_round` | 299 秒仍 `running`，300 秒转 `paused` | PASS |
| 9 | 采样间隔超过 6 秒不补记 | 计时验收 `9`×3；单元 `a_gap_longer_than_six_seconds_is_not_credited` | 跳 600 秒只补 1 000 ms | PASS |

补充覆盖（不在九项之内，但属于本轮要求）：

| 要求 | 断言 |
|---|---|
| 休息 5 分钟、从接受时刻开始、不要求输入 | 计时验收 休息×5 |
| 休息期间学习冻结 | 计时验收 `休息期间学习时间冻结在提醒时的 2 700 000 ms` |
| 只生成一次提醒 | 计时验收 `2`、`3` |
| 提醒去重 / 忽略后不再提醒 | 计时验收 `2`；单元 `dismissing_keeps_the_round_quiet` |
| 轮次 ID 管理 | 计时验收 提醒 id 检查；单元 `starting_a_new_round_resets_the_round_id` |
| 手动结束不因 IDE 在前台复用旧轮次 | 计时验收 手动结束×3；单元 `finishing_a_round_does_not_restart_it_while_the_ide_stays_in_front` |
| 时钟倒退不产生负值 | 单元 `a_backwards_clock_credits_nothing_and_never_goes_negative` |
| 重复时间戳不重复计入 | 单元 `a_repeated_timestamp_is_not_credited_twice` |
| 手动暂停优先于环境暂停 | 单元 `a_manual_pause_outranks_an_environmental_one` |
| 服务层命令与提醒的往返 | 单元 `a_command_reaches_the_tracker_through_the_queue`、`the_service_publishes_the_timer_alongside_the_verdict` |

### 8.1b 重启闩门的十四项，逐项对账

第二轮修正（`f6b57d3`）要求新增 14 项。全部使用 `MockClock`，按真实单调时间推进，不依赖固定样本次数。

| # | 要求 | 断言位置 | 实际值 | 结果 |
|---|---|---|---|---|
| 1 | Manual Finish 后同一 IDE 持续 30 分钟仍不开轮 | 单元 `gate_1` | 走满 30 分钟，`state` 始终 `Stopped` | PASS |
| 2 | Other 稳定 10 秒后返回学习应用可开新轮 | 单元 `gate_3`；探针 `stable-return` | `other_for(11)` → 返回去抖 → 01:41 开 `round-2` | PASS |
| 3 | Other 停留 9 秒后返回**不**开新轮 | 单元 `gate_9` | 9 秒未达阈值，`Stopped` 保持 | PASS |
| 4 | 返回过程 `CandidateStudy` 阶段不被误判为离开 | 单元 `gate_10` | 逐拍走进 `CandidateStudy`，闩锁不打开 | PASS |
| 5 | 两个白名单应用之间切换不解除闩锁 | 单元 `gate_13`；探针 `app-switch` | IDE ↔ 编辑器切换全程 `Stopped` | PASS |
| 6 | SelfWindow 20 秒（容忍期内）不解除 | 单元 `our_own_window_is_never_a_stable_other`（前半）；探针 `self-window` | `self_window_retained`，不开轮 | PASS |
| 7 | SelfWindow 超 30 秒不解除 | 同上（后半）；探针 `self-window` | `self_window_expired`，仍不开轮 | PASS |
| 8 | Unknown 前台不解除 | 单元 `an_unknown_foreground_is_never_a_stable_other`；探针 `unknown` | 全程 `Stopped` | PASS |
| 9 | stale sample 不解除 | 单元 `a_stale_sample_is_inactive_rather_than_other` | `SessionInactive`，`departed` 不置位 | PASS |
| 10 | 锁屏与休眠不解除 | 单元 `a_locked_session_is_inactive_rather_than_other` | 锁屏 / 休眠逐拍注入，均为 `SessionInactive` | PASS |
| 11 | 全屏 DND 不解除 | 单元 `a_fullscreen_window_is_never_a_stable_other`；探针 `fullscreen` | `CandidateOther`，不开轮 | PASS |
| 12 | 手动 `StartRound` 始终可开新轮 | 单元 `gate_2`；探针 `manual-start` | 关闩锁状态下直接开出 `round-2` | PASS |
| 13 | 重复 `FinishRound` 是 no-op、`round_id` 唯一、`completed_sessions` 只 +1 | 单元 `stats_9` | 连按两次结束，计数仍为 1 | PASS |
| 14 | 上一轮摘要不被新轮覆盖 | 单元 `gate_12` | 新轮开启时 `last_round` 仍在，首个计入样本才清空 | PASS |

另有 `gate_8`（stale 之后稳定返回仍可开轮）与 `a_glance_away_keeps_the_study_app_but_drops_its_stability` 覆盖两条相邻路径。

第九个探针场景 `manual-finish` 是 #1 的可视版本：走满 30 分钟时间线，`gate` 只在状态转换时打印，全程仅出现一次 `awaiting_departure`。

### 8.2 全量结果

| 套件 | 命令 | 结果 |
|---|---|---|
| 单元测试 | `cargo test --offline --lib` | **119/119**（tracker 44、service 7、scene 36、self_window 9、windows_source 8、study 6、mock 3、clock 3、lifecycle 2、根模块 4） |
| 白名单识别 | `cargo test --offline`（`tests/whitelist_recognition.rs`） | **4/4** |
| **Day 3 计时验收** | `node tests/context-timer-e2e.mjs` | **79/79**，1 NOT TESTED |
| Day 2 场景验收 | `node tests/context-scene-e2e.mjs` | **52/52**，2 NOT TESTED |
| Day 1.1 全屏 | `node tests/context-fullscreen-e2e.mjs` | **24/24** |
| Day 1.1 自身窗口 | `node tests/context-self-window-e2e.mjs` | **27/27** |
| V0.3 互动 | `node tests/interaction-e2e.mjs` | **18/18** |
| V0.3 动画 | `node tests/animation-e2e.mjs` | **24/24** |
| V0.3 角色 | `node tests/avatar-e2e.mjs` | **31/31** |
| V0.3 产物 | `python tests/verify-artifacts.py` | **26/26** |
| 前端构建 | `npm run build` | 通过（879.53 kB / gzip 235.37 kB） |

---

## 9. NOT TESTED 清单

用户要求**保留、不得改为 PASS** 的三个环境测试项：

| # | 项目 | 状态 | 原因 |
|---|---|---|---|
| 1 | 全屏勿扰（`fullscreen_dnd`）在真实全屏独占窗口下的触发 | `NOT TESTED` | 需要宿主机上出现一个真正的独占全屏窗口；本轮只以注入样本与单元测试覆盖判定与计时行为 |
| 2 | 锁屏 / 休眠（`session_locked` / `system_suspended`）在真实通知下的暂停 | `NOT TESTED` | 需要宿主机真实锁屏与睡眠；Day 2 已记录一次真实的锁屏 transcript（`tests/artifacts/context/locked-session-observation.json`），未在本轮重采 |
| 3 | 会话断开 / 连接（`disconnect` / `connect`）下的暂停与恢复 | `NOT TESTED` | 需要切换到锁屏工作站或远程会话；本轮以事件注入覆盖 |

这三项在 Day 1、Day 1.1、Day 2 报告中均为 `NOT TESTED`，本轮**保持原状**。

本轮新增一项 `NOT TESTED`（只影响验收脚本，不影响产品）：

| 项目 | 状态 | 原因 |
|---|---|---|
| `session_locked` / `system_suspended` / `fullscreen_dnd` 三个暂停原因的**实时**触发 | `NOT TESTED` | 与上表 1–3 同源；计时验收脚本只用前三个原因做了端到端断言，其余三个在单元测试中以注入事件覆盖 |

---

## 10. 性能与资源

计时层不引入线程、不引入定时器、不引入睡眠。一拍的代价是：

- 若干次整数比较与加法；
- 提醒判定最多 1 次比较；
- `snapshot()` 构造一个 `TrackerSnapshot`，其中 `round_id` 是一次 `String` 克隆。

`ContextService` **没有**增加线程数：tracker 与分类器同住在既有的 `context-sampler` 线程上，本地所有权，无锁竞争。命令与提醒各走一条有界队列（32 / 16），UI 不 drain 也不会无限增长。

唯一新增的锁是 `ServiceSnapshot.timer` 带来的快照体积增大（多一个结构体），与既有的 `Mutex<Option<ServiceSnapshot>>` 共用同一把锁，不增加锁数量。

实测 119 项单元测试总耗时 0.62 s；计时验收脚本（含 cargo build）约 55 s，其中 45 分钟时间线与 30 分钟闩锁时间线的回放本身是毫秒级。

---

## 11. 修改文件清单

### 11.1 第一版实现（`802478b`）

| 文件 | 变更 | 行数 |
|---|---|---|
| `src-tauri/src/context/tracker.rs` | 新建 | 1414 |
| `src-tauri/src/context/service.rs` | 修改 | +230 / -2 |
| `src-tauri/src/context/mod.rs` | 修改 | +6 / -1（导出） |
| `src-tauri/src/bin/context_probe.rs` | 修改 | +357（`--track-timeline`，九个场景） |
| `tests/context-timer-e2e.mjs` | 新建 | 476 |

合计 5 文件，+2480 / -6。

### 11.2 重启闩门与 `ForegroundStability`（`f6b57d3`）

| 文件 | 变更 |
|---|---|
| `src-tauri/src/context/scene.rs` | `ForegroundStability` 八变体、`SceneVerdict.foreground_stability`、`stability_of` 统一推导、非学习应用 10 秒去抖、`SceneReason::as_str()` |
| `src-tauri/src/context/tracker.rs` | `TrackerInput` 用 `foreground_stability` 替换 `self_window`、`advance_gate` 重写为两事实机器、删除 `departure_samples` / `return_samples` / `DEPARTURE_SAMPLES`、`RestartGate::as_str()` |
| `src-tauri/src/context/mod.rs` | 导出 `ForegroundStability` |
| `src-tauri/src/bin/context_probe.rs` | `--restart-gate-timeline` 九个闸门场景、`gate` 事件只在四元组变化时输出 |
| `tests/context-timer-e2e.mjs` | +30 项闸门断言 |

合计 6 文件（含报告），+1681 / -57。`tests/artifacts/` 的产物抖动未纳入提交。

---

## 12. 已知取舍与遗留

### 12.1 手动结束后的重启语义（已按 §5.4 修正）

计划书 §5.4 的原文是"同一学习应用持续前台不自动开启新轮，直到手动开始或有效离开后重新进入学习场景"。第一版实现偏离了这条，`finish` 之后下一拍只要还有信用就开 `round-2`；**本轮已修正**，`finish_round` 之后的行为是：

```
finish_round(Finished)
        │
        ▼
  gate = AwaitingDeparture      ← 闩锁关闭，状态 stopped
        │
        ├── 用户点 start_session ─────────────────────────▶ gate = Open，开新轮
        │
        └── 分类器先报 stable_other（有效离开）
                    │
                    └── 再报 stable_study（稳定回到学习场景）─▶ gate = Open，开新轮
```

只关闩锁的是 `RoundEnd::Finished` 一种。休息跑完（`BreakCompleted`）或跳过（`BreakSkipped`）是自然结束，下一轮可以直接开。

因此"用户在 IDE 里点结束、然后继续写代码"现在看到的是：轮次停住，不再自动重开，直到他真的离开（≥10 秒的已知其他应用）再回来，或者手动点开始。`gate_1` 覆盖 30 分钟不间断 IDE 仍 `stopped`，`gate_2` 覆盖手动开始，`gate_3` 覆盖离开再返回。

### 12.2 自我窗口容忍期内不算暂停

`SelfWindow` 在 30 秒容忍期内由分类器返回 `Scene::Study` + `study_allowed = false`，所以 `pause_reason()` 返回 `None`，轮次保持 `running`。这是刻意的：轮次不会因为用户摸一下兔子就进入暂停态，UI 也不该闪一下"已暂停"。

超过 30 秒才转为 `paused` + `context_ineligible`。两条路径都有断言（`our_own_window_credits_nothing_but_keeps_the_round` 与 `staying_in_our_own_window_past_the_grace_pauses_the_round`）。

### 12.3 统计口径：`completed_sessions` 与 `completed_breaks` 是两个问题

`TrackerSnapshot` 里有两个计数，含义不同，不能互换：

| 字段 | 何时 +1 | 说明 |
|---|---|---|
| `completed_sessions` | **每一次**轮次结束 | 手动结束 `Finished`、休息完成 `BreakCompleted`、跳过休息 `BreakSkipped` 都算 |
| `completed_breaks` | **仅** `BreakCompleted` | 跳过休息计一个 session，但不计一个 break |

两条关键约束：

- 只有 `round_id` 存在时才计数，所以重复按"结束"是 no-op，不会重复累加（`stats_9`）。
- 一次休息跑完，两个计数各 +1；一次休息被跳过，只有 `completed_sessions` +1（`stats_10`）。

探针 `summary` 里的 `finished` 字段是第三样东西——它只统计 `BreakFinished` 提醒的出现次数，与上面两个计数无关。在 `break` 场景里三者都是 1，在 `finish` 场景里分别是 1 / 0 / 0。这是探针的输出口径，不是产品缺陷，记在此处以免误读。

### 12.5 `ForegroundStability`：为什么必须由分类器回答

这是本轮第二个修正，起因是一个真实的语义缺陷：

```
Scene::Idle + SceneReason::NoQualifyingWindow
    ├── 「用户切到了浏览器」              ← 稳定离开
    └── 「IDE 正在回来，还没过去抖期」    ← 不是离开
```

这两种情况在 `scene`、`reason`、`stable` 三个字段上**完全一样**。原因在于 `stable` 描述的是**学习应用**是否稳定，它对"非学习前台"没有任何话说。

第一版的补法是让 tracker 数样本（`departure_samples` 累计到 10 才认），这只是让 bug 晚 10 拍出现：返回学习应用时，分类器本来就要走 10 拍 `Idle/NoQualifyingWindow` 去抖，闩锁把这段当成"重新离开"，于是第 11 拍一稳定就开轮。逐拍诊断的输出是证据：

```
back step=1  scene=Idle  reason=NoQualifyingWindow  gate=AwaitingDeparture  state=Stopped
...（1..9 全是 Idle/NoQualifyingWindow）
```

所以本轮把判定上移到**唯一跑去抖的那一层**。`SceneVerdict` 新增：

```rust
pub enum ForegroundStability {
    CandidateStudy(StudyApp),   // 学习应用正在去抖
    CandidateOther,             // 已知非学习应用正在去抖
    StableStudy(StudyApp),      // 学习应用已通过稳定性验证
    StableOther,                // 已知非学习应用已通过稳定性验证
    SelfWindowRetained,         // 自己的窗口，容忍期内
    SelfWindowExpired,          // 自己的窗口，超出容忍期
    Unknown,                    // 前台读不到
    SessionInactive,            // 锁屏 / 休眠 / 断开 / stale sample
}
```

`observe()` 返回前统一推导一次（`stability_of`），不在 20 多个 `mk()` 调用点各传一遍：

| 最终状态 | `ForegroundStability` | 判据 |
|---|---|---|
| `Study` | `StableStudy(app)` | `observe_study_app` 只在去抖满足后才报 `Study` |
| `Idle` + 存在学习候选 | `CandidateStudy(app)` | `candidate` 非空 |
| `Idle` + 非学习候选未满 10 s | `CandidateOther` | `now - other_candidate_since_ms < 10 s` |
| `Idle` + 非学习候选满 10 s | `StableOther` | 同上，`>= 10 s` |
| `Rest` (`idle_threshold`) | `StableOther` | 需要真实时间累积才能到达 |
| `Dnd` (全屏) | `CandidateOther` | 已确认的前台，但"算不算离开"由计时层自己决定 |
| `Paused` | `SessionInactive` | 锁屏 / 休眠 / 断开 |
| `Unavailable` + `stale_sample` | `SessionInactive` | 断层不说明用户去了哪儿 |
| `Unavailable` + 其他 | `Unknown` | 读不到不等于离开 |
| 任一状态 + 自己的窗口 | `SelfWindowRetained` / `SelfWindowExpired` | **优先于场景**，容忍期内分类器报 `Study`（保留上下文），越界后报裸 `Idle`，两种都不是离开 |

三条不变式，各有测试：

1. **SelfWindow 永远不是 `StableOther`**——`our_own_window_is_never_a_stable_other`。
2. **`Unknown` / stale / 锁屏 / 休眠永远不是 `StableOther`**——`an_unknown_foreground_is_never_a_stable_other`、`a_locked_session_is_inactive_rather_than_other`、`a_stale_sample_is_inactive_rather_than_other`。
3. **全屏永远不是 `StableOther`**——`a_fullscreen_window_is_never_a_stable_other`。

对非学习应用的去抖是**补上的**，不是新机制：复用分类器已有的 `candidate` 思路与单调时钟，阈值直接取 `study_stable_ms()`（10 秒），两侧的往返成本一致。

一个实现细节值得记下，因为它踩过一次：`other_candidate_since_ms` 测量的是"前台不是学习应用"这一段**连续**时长，所以

- 它**不能**在 `reset_tracking()` 里被清掉——否则每一个 other 样本都会把它重置为"现在"，阈值永远达不到；
- 它的清零点必须显式放在**结束这段连续时长的分支**上：进入学习应用、自己的窗口、全屏、rest、锁屏/休眠、unknown、stale。

`any_other_foreground_ends_the_non_study_stretch` 锁住后一条。

闸门的最终规则因此退化成两个事实，tracker 里不再有任何样本计数：

```rust
match input.foreground_stability {
    StableOther   => self.departed = true,          // 有效离开
    StableStudy(_) if self.departed => self.open_gate(),  // 稳定返回
    _ => {}                                          // 其余都是"还没说清"
}
```

`departed` 是一个"记住"位而不是计数器：没有它，一段模糊期（自己的窗口、锁屏、stale）之后的第一个 `StableStudy` 会被当成本轮从未发生的"返回"，闩锁就此打开——正是 `gate_10` 要防的事。

### 12.4 未完成的部分

- SQLite 学习记录：本轮只在内存里累计，进程退出即丢失。
- 学习陪伴 UI：`TrackerSnapshot` 与 `TimerCue` 已经可以从 `ContextService` 读到，但没有接到前端。
- 目标时长可配置：`TrackerConfig` 已经支持，但没有暴露到 UI 或配置文件。

---

## 13. 复现命令

```bash
cd desktop-companion/src-tauri

# 计时引擎的九个场景，逐条时间线（JSON 每行一条）
for s in boundary snooze break pause switch self-window idle gap finish; do
  ./target/debug/context_probe.exe --track-timeline --scenario $s
done

# 重启闩门的九个场景，只输出状态转换
for s in manual-finish stable-other quick-return stable-return self-window \
         unknown fullscreen manual-start app-switch; do
  ./target/debug/context_probe.exe --restart-gate-timeline --scenario $s
done

# 单元测试（含 tracker 44 项、scene 36 项、service 7 项）
cargo test --offline --lib

cd ..

# Day 3 验收（79 项）
node tests/context-timer-e2e.mjs

# 回归
node tests/context-scene-e2e.mjs          # Day 2，52 项
node tests/context-fullscreen-e2e.mjs     # Day 1.1，24 项
node tests/context-self-window-e2e.mjs    # Day 1.1，27 项
npm run build
```

V0.3 的三项浏览器测试需要 dev server 在 1420 端口运行：

```bash
npm run dev -- --port 1420 --strictPort &
node tests/interaction-e2e.mjs              # 18 项
node tests/animation-e2e.mjs                # 24 项
node tests/avatar-e2e.mjs                   # 31 项
python tests/verify-artifacts.py            # 26 项
```
