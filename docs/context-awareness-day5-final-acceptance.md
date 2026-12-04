# Context Awareness — Day 5 最终稳定性验收

- 日期：2026-12-04
- 分支：`feature/context-awareness-v04`
- 验收基线：`8585b84ea354c2581e83bc1d122fedb01fb502ba`（Day 5 实现）
- Day 5 报告提交：`1ee8f076d0f1ddf990b2a3cf3a55958138f8ac7d`
- 验收修复提交：`3227525e0d38beedbea8e0cd27450e308da24cba`
- 验收文档提交：本提交

## 0. 结论

Day 5 最终稳定性验收通过。Sleep 时序、Scheduler 生命周期、30 分钟模拟运行和 Day 1–Day 5 核心回归均已完成，没有 FAIL；仅保留 3 项需要真实宿主机锁屏/睡眠/独占全屏注入的 NOT TESTED，以及既有的正常沙箱 WebView2 白屏发布阻塞记录。

本轮未修改模型、骨骼、材质、蒙皮权重或 `RestartGate` 语义，未接入 ASR、LLM、TTS，未执行 Day 6 工作。

| 类别 | 结果 |
|---|---|
| Sleep 时序稳定性（10 次） | PASS 10/10 |
| Scheduler 生命周期 | PASS |
| 30 分钟模拟运行 | PASS |
| 真实 GLB Morph 残留（10 次） | PASS |
| Day 5 稳定性脚本 | PASS 20/20 |
| Day 5 行为专项 | PASS 22/22 |
| 行为实机检查 | PASS 7/7 |
| Day 1–Day 5 前端/上下文/原生回归 | PASS（见第 6 节） |
| 真实锁屏/睡眠/独占全屏注入 | NOT TESTED（环境限制） |
| 正常沙箱 WebView2 | 既有白屏阻塞，未修复 |

## 1. 本轮修复

最终验收过程中发现并修复了两个行为层问题：

| 问题 | 根因 | 修复 |
|---|---|---|
| 自主 `Curious` 从不执行 | `BehaviorDirector.autonomousAction()` 对 `Curious` 直接返回 | 改为正常派发，并通过既有 `touchEar()` 执行，时长取 `BehaviorConfig.scheduler.curious.durationMs` |
| OnBreak 期间仍出现自主眨眼/摇耳 | 每次 `observe()` 的通用 `resume("session_active")` 覆盖了进入休息时的暂停；后续 OnBreak 快照不再触发暂停 | `observe()` 直接按 `sessionInactive` / `dnd` / `onBreak` 计算暂停，重复 OnBreak 快照持续保持暂停；离开 OnBreak 后才恢复 |

同时收紧了测试 harness，未改变产品语义：

- `animation-e2e.mjs` 在场景级断言前冻结 mock awareness，并停用行为快照转发，避免基线 watcher 在 Sleep 表情采样时重新写入 Idle。
- `day5-final-stability.mjs` 的测试替身按 Blink clip 时长自然清除权重，区分“动作进行中”和“动作结束后残留”。

## 2. Sleep 时序稳定性

使用 `MockClock`、固定随机种子 `20261204`，连续运行 10 次，每次完整经历：

`Idle → BreakDue → OnBreak(Sleep) → 重复 OnBreak 快照 → 用户触摸耳朵 → Running → BreakCompleted → WakeUp → Idle`

| 检查 | 结果 | 证据 |
|---|---|---|
| 10/10 次进入 Sleep | PASS | 每次 `mode === "sleepy"` |
| 10/10 次 OnBreak 调度暂停 | PASS | 每次 `scheduler.isPaused() === true` |
| 重复 OnBreak 快照不覆盖 Sleep | PASS | 12 次重复快照后无 Idle 写入 |
| Sleep 下触摸耳朵可响应 | PASS | 10/10 恢复 `sleepy`，动作锁结束后回到姿态 |
| WakeUp 只消费一次 | PASS | 每次 `accepted WakeUp === 1` |
| Sleepy/Blink Morph 无残余 | PASS | 10 次结束权重均为 `0` |
| 固定种子可重复 | PASS | 10 次 controller 事件序列完全一致 |
| Scheduler 实例回收 | PASS | 每次创建 1 个、销毁后回到基线 |

30 分钟模拟运行统计：

| 指标 | 数值 |
|---|---|
| 自主 Blink | 218 |
| 自主 EarWiggle | 32 |
| 自主 Curious | 14 |
| 自主学习动作 | 0（Rest 全程暂停） |
| 动画 clip 总数 | 250 |
| 学习完成庆祝 | 1 次 |
| 休息完成唤醒 | 1 次 |
| 主动消息事件键 | 2 个，均唯一 |
| 时间线条目 | 1432 |
| 结束状态 | 1 个 Scheduler，已安全销毁 |

## 3. Scheduler 生命周期

| 检查 | 结果 | 证据 |
|---|---|---|
| 单实例 | PASS | 创建后 `liveInstances === 1` |
| `start()` 幂等 | PASS | 重复调用仍只有一组 3 个 deadline |
| 重复订阅不翻倍 | PASS | 两个订阅者收到完全相同的事件序列 |
| `dispose()` 幂等 | PASS | 连续销毁两次只递减一次 |
| Vue 卸载停止 | PASS | 销毁后 `liveInstances === 0` |
| 重新挂载不重复启动 | PASS | 页面重载后 `liveInstances === 1` |
| 页面重载不重放历史事件 | PASS | 历史庆祝/唤醒计数为 `0` |

实机检查在 headless Edge 中加载真实 Vite 应用，并执行一次完整 `reload`；重载后 Scheduler 数量仍为 1。

## 4. 30 分钟长跑

模拟覆盖 Idle、Study、Rest、Sleep、DND、用户交互打断、学习完成庆祝和休息完成唤醒。

| 检查 | 结果 |
|---|---|
| 自主眨眼、摇耳、好奇均发生 | PASS |
| Study 状态降低动作频率 | PASS（`studyMultiplier = 1.6`） |
| Rest / OnBreak 暂停自主动作 | PASS（自主 clip 新增 0） |
| DND 不发送主动消息 | PASS |
| 用户交互优先于低优先级动作 | PASS |
| 学习完成只庆祝一次 | PASS |
| 休息完成只唤醒一次 | PASS |
| 消息事件键唯一 | PASS |
| 动作队列有界、无堆积 | PASS |
| 长跑结束 Scheduler 正常销毁 | PASS |

## 5. 真实模型验证

在真实 GLB 上执行 10 次 `sleepy → idle` 循环：

- 每次 Sleep 阶段 `Eye_L.sleepy` / `Eye_R.sleepy` 峰值均为 `1`。
- 每次回到 Idle 后，`sleepy`、`blink`、`happy`、`surprised`、`Mouth.aa` 最大残留均不超过 `0.03`，实测全部为 `0`。
- 未重新创建骨骼、未写角色根 Transform、未覆盖六根耳骨。

实际原生窗口截图：`desktop-companion/tests/artifacts/v04-day5/day5-desktop-actual.png`。本轮仅修改行为调度，模型、材质与窗口外观未变化。

![Day 5 实际桌面运行](../desktop-companion/tests/artifacts/v04-day5/day5-desktop-actual.png)

## 6. Day 1–Day 5 回归

### 前端

| 套件 | 结果 | 日志 |
|---|---|---|
| TypeScript / Vite 构建 | PASS | `tests/artifacts/v04-day5-final/build.log` |
| 角色 / VRM | PASS 31/31 | `postfix-avatar.log` |
| 交互 | PASS 18/18 | `postfix-interaction.log` |
| 动画 | PASS 24/24 | `postfix-animation.log` |
| 学习面板 | PASS 49/49 | `postfix-study-panel.log` |
| 行为专项 | PASS 22/22 | `behavior-regression.log` |
| 行为稳定性 | PASS 20/20 | `day5-final-stability.log` |
| 行为实机检查 | PASS 7/7 | `behavior-live.log` |

### 上下文

| 套件 | 结果 |
|---|---|
| 全屏判定 | PASS 24/24 |
| 生命周期 | PASS 26/26 |
| 场景识别 | PASS 52/52，2 NOT TESTED |
| 自身窗口 | PASS 27/27 |
| 计时器 | PASS 79/79，1 NOT TESTED |

### Rust / 原生

| 套件 | 结果 |
|---|---|
| Rust 单元测试 | PASS 167/167 |
| 持久化专项 | PASS 14/14 |
| 白名单识别 | PASS 4/4 |
| 原生 IPC | PASS 35/35 |
| UI 精修与联动 | PASS 7/7 |

## 7. NOT TESTED 与发布阻塞

| 项目 | 状态 | 原因 |
|---|---|---|
| 真实锁屏触发 `session_locked` 暂停 | NOT TESTED | 验收运行时宿主机会话为 active，无法在不影响当前桌面的前提下注入真实锁屏 |
| 真实系统睡眠触发 `system_suspended` | NOT TESTED | 需要真实休眠/唤醒，自动化环境不可控 |
| 独占全屏注入 `fullscreen_dnd` | NOT TESTED | 需要真实独占全屏窗口；几何判定已由全屏窗口回归覆盖 |

以上三项均在单元测试中以注入事件覆盖，未标记为 PASS。

正常沙箱 WebView2 仍存在白屏阻塞，状态未改变，也未标记为已修复；该问题继续作为发布阻塞记录保留，不属于 Day 5 行为系统回归。

## 8. 约束核对

- 未新增 GLB 资产。
- 未修改 V2 Final 模型、骨骼、蒙皮权重或材质。
- 未增加 Rust 轮询。
- 未修改学习计时、SQLite 持久化或 `RestartGate` 语义。
- 未修改 WebView2 沙箱诊断配置。
- 未接入 ASR、LLM、TTS。

本轮产品代码改动仅限 `desktop-companion/src/behavior/director.ts`；其余为测试、证据和文档。

## 9. 证据索引

目录：`desktop-companion/tests/artifacts/v04-day5-final/`

- `day5-final-stability.json` / `.log`：20 项稳定性检查与 30 分钟统计
- `behavior-regression.json` / `.log`：22 项行为专项
- `behavior-live-check.json` / `behavior-live.log`：实机 Scheduler 与真实 Morph
- `morph-residue.json`：10 次真实 GLB Morph 采样
- `context-*.log`、`context-regressions.json`：Day 1–Day 4 上下文回归
- `rust-cargo-test.log`、`native-ipc-e2e.log`、`ui-polish.log`：原生回归
- `postfix-*.log`：行为修复后的前端复跑

## 10. 提交记录

| 提交 | 内容 |
|---|---|
| `8585b84` | Day 5 自主行为与情绪系统实现 |
| `1ee8f07` | Day 5 验收报告 |
| `3227525` | 最终稳定性修复、回归测试与验收证据 |
| 本提交 | Day 5 最终验收文档 |

Day 5 至此关闭，停止开发，等待 Day 6 授权。
