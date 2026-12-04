# Context Awareness — Day 5 报告：自主行为与情绪系统

- 日期：2026-12-04
- 分支：`feature/context-awareness-v04`
- 实现提交：`8585b84ea354c2581e83bc1d122fedb01fb502ba`
- 前置提交：`28ffa1e` 学习轮次持久化修复、`c7feb6e` Day 4.1 诊断和验收资料
- 计划书：`docs/Usagi_V0.4_9CE6AF84E7A5B8E5A6B9E9AABCE7BBBBE5808FE8A188E4A6.md`
- 前置报告：`docs/context-awareness-day4-1.md`

## 0. 结论

Day 5 已完成自主行为决策、调度、仲裁、情绪映射和本地规则主动消息。角色继续复用现有 GLB、`AnimationMixer`、Morph Targets、`UsagiEarController` 与 `UsagiBodyController`，没有新增资产、骨骼、蒙皮改动或根 Transform 写入。

最终结果：

| 套件 | 结果 |
|---|---|
| TypeScript / Vite 构建 | ✅ |
| 行为专项 | 20/20 |
| 行为实机检查（重载后单 Scheduler） | 4/4 |
| 角色 / VRM 回归 | 31/31 |
| 交互回归 | 18/18 |
| 动画回归 | 24/24 |
| 学习面板 | 49/49 |
| Day 4 原生 IPC | 35/35 |
| Day 4 UI 精修与联动 | 7/7 |
| Rust 单元测试 | 167/167 |
| 持久化专项 | 14/14 |
| 白名单识别 | 4/4 |

正常沙箱 WebView2 仍为白屏阻塞项，状态未改变，也未标记为修复。

## 1. 模块结构

新增 `desktop-companion/src/behavior/`：

| 文件 | 职责 |
|---|---|
| `policy.ts` | `BehaviorPolicy`：只把输入映射为 `BehaviorIntent` |
| `scheduler.ts` | `BehaviorScheduler`：有界随机自主待机动作 |
| `arbiter.ts` | `BehaviorArbiter`：优先级、动作锁和姿态恢复 |
| `director.ts` | `BehaviorDirector`：连接快照、事件、时间线和消息 |
| `emotionController.ts` | 把 Intent 映射到既有动画与控制器接口 |
| `messages.ts` | 本地规则主动消息、冷却和事件去重 |
| `clock.ts` | 生产单调时钟与 `MockClock` |
| `random.ts` | 可注入种子的 `SeededRandom` |
| `config.ts` | 全部行为时间参数 |

`App.vue` 只负责创建一次 Director、转发快照和交互事件，并用 `requestAnimationFrame` 驱动 `tick()`。`AvatarStage.vue` 只转发既有 `setMode()`、`playHappy()`、`playSurprised()`、`touchEar()` 和 `debugPlayClip()`，没有重新实现动画。

## 2. BehaviorPolicy

输入：

- 当前 Scene 与 `ForegroundStability`
- `StudyTracker` 的 Timer 状态、暂停原因和上一轮事件
- 当前会话状态：`active` / `locked` / `suspended`
- 全屏 DND 与手动 DND 配置
- 用户交互事件

输出 `BehaviorIntent`，至少支持：

`Idle`、`Study`、`Rest`、`Sleep`、`WakeUp`、`Celebrate`、`Happy`、`Curious`、`Surprised`、`Calm`，以及自主 `Blink`、`EarWiggle`。

Policy 本身不访问 Three.js，不写骨骼，也不调用动画层。

## 3. BehaviorScheduler

- `Blink`：3–7 秒
- `EarWiggle`：20–45 秒
- `Curious`：45–90 秒
- Study 模式统一乘以 `1.6`，降低频率
- 使用 `performance.now()` 驱动的单调时钟，`setInterval` 不是权威调度时钟
- 支持 `MockClock` 与固定随机种子，序列可复现
- 支持 `pause()` / `resume()` / `dispose()`
- 锁屏、挂起、断开和 OnBreak 时暂停
- 恢复时保留剩余延迟
- 长时间停滞后，只放行一个到期动作，其余到期动作顺延，避免集中爆发
- `requestAnimationFrame` 只调用 `tick()`，不会在组件重挂载时重复创建 Scheduler

## 4. 仲裁顺序

实现采用数值越小优先级越高：

1. 用户交互：`0`
2. 锁屏 / 休眠安全姿态：`1`
3. 手动 DND：`2`
4. 学习与休息事件：`3`
5. 自主睡眠与唤醒：`4`
6. 自主待机：`5`

持久姿态和瞬时动作分开保存。`Happy`、`Curious`、`Surprised`、`Celebrate`、`WakeUp` 等瞬时动作由动作锁保护；结束计时到达后，Arbiter 再恢复当时的持久姿态。因此 `Happy` 不会被下一帧 `Idle` 覆盖，动作结束后也能回到 `Study`、`Rest` 或手动困倦模式。

事件去重：

- 学习完成：`session_id`
- 休息完成：`session_id + break_completed`
- 主动消息：事件键
- 页面首次快照只恢复状态，不重放历史庆祝

特别覆盖：

- `SkipBreak` 后的 `roundStarted`
- `OnBreak → Running`
- `BreakDue → OnBreak`
- `Sleep → WakeUp`
- `Sleep` 状态下触摸耳朵
- 页面重载后不重复庆祝

## 5. EmotionController

第一版情绪：

| 情绪 | 复用接口 |
|---|---|
| Happy / Celebrate | `playHappy()` |
| Sleepy | `setMode("sleepy")`，复用既有 Sleep 片段 |
| Curious | `touchEar()` 左右交替 |
| Surprised | `playSurprised()` |
| Calm / Study / Idle | `setMode("idle")` |
| WakeUp | `setMode("idle") + touchEar("R", 0.6)` |
| Blink / EarWiggle | 既有 `Blink` / `EarWiggle` 片段 |

没有创建新骨骼、没有写角色根 Transform、没有直接覆盖六根耳骨、没有重制既有动画。

## 6. 主动消息

第一版只使用本地固定规则文本，不调用 LLM、ASR 或 TTS，不产生 API 费用。

- 支持手动关闭：`proactiveMessages`
- 全屏 DND 不发送
- 按消息类型冷却
- 同一个学习 / 休息事件只发送一次
- DND 抑制的消息也视为已消费，离开全屏后不会补发陈旧问候

## 7. 自动化测试

`desktop-companion/tests/behavior-regression.mjs`，20 项全部通过：

| # | 验收项 | 结果 / 证据 |
|---|---|---|
| 1 | Idle 自主眨眼 | ✅ |
| 2 | Idle 自主摇耳 | ✅ |
| 3 | Study 降低动作频率 | ✅ Idle 43 次 / Study 28 次 |
| 4 | Rest 进入 Sleep | ✅ 并暂停自主调度 |
| 5 | OnBreak → Running 恢复调度 | ✅ |
| 6 | 返回电脑触发 WakeUp | ✅ |
| 7 | 学习完成只庆祝一次 | ✅ Celebrate = 1 |
| 8 | 休息完成只唤醒一次 | ✅ WakeUp = 1 |
| 9 | DND 禁止主动消息 | ✅ 消息数组为空 |
| 10 | 用户交互打断低优先级动作 | ✅ |
| 11 | Happy 不被 Idle 覆盖 | ✅ |
| 12 | Sleep 能响应用户触摸 | ✅ |
| 13 | 动作结束正常恢复 | ✅ `restore:idle` |
| 14 | 连续运行 30 分钟无动作堆积 | ✅ Blink 345 / EarWiggle 51 / Curious 24 |
| 15 | 页面重新挂载不重复启动 Scheduler | ✅ 实机 `liveInstances = 1` |
| 16 | MockClock 与固定种子可重复 | ✅ 两次序列一致 |
| 17 | 手动困倦在瞬时动作后恢复 | ✅ |
| 18 | 超期自主动作不集中爆发 | ✅ 只放行 1 个 |
| 19 | 主动消息事件键幂等 | ✅ 第二次返回 `null` |
| 20 | Scheduler 安全销毁 | ✅ live instance 计数归位 |

运行：

```powershell
cd desktop-companion
npm run test:behavior
npm run test:behavior:live
node tests/behavior-timeline.mjs
```

实机检查另外验证：

- 开发态只挂载一个 BehaviorDirector
- Scheduler 已启动
- 页面重载后仍只有一个 live Scheduler

## 8. 行为时间线与截图

行为时间线 JSON：

`desktop-companion/tests/artifacts/v04-day5/behavior-timeline.json`

固定 `MockClock`、种子 `12345`、非 Study 模式，90 秒内产生 18 个自主动作。每个动作按“距该动作上一次触发”的间隔判定，全部落在配置范围内。节选：

| 时刻 | 动作 | 距上次同动作 | 配置 |
|---|---|---|---|
| 7000 ms | Blink | 7000 ms | 3000–7000 ms |
| 27750 ms | EarWiggle | 27750 ms | 20000–45000 ms |
| 67000 ms | Curious | 67000 ms | 45000–90000 ms |

实际桌面窗口截图（诊断兜底模式启动，从真实桌面截图中裁出原生窗口）：

![Day 5 原生桌面窗口](../desktop-companion/tests/artifacts/v04-day5/day5-native-window.png)

浏览器实机运行与重载后截图：

- `desktop-companion/tests/artifacts/v04-day5/day5-live-idle.png`
- `desktop-companion/tests/artifacts/v04-day5/day5-live-after-reload.png`

## 9. 全量回归

### V0.3

| 套件 | 结果 |
|---|---|
| 角色 / VRM | 31/31 |
| 交互 | 18/18 |
| 动画 | 24/24 |

### Day 1 / Day 1.1 / Day 2 / Day 3 / Day 4

| 套件 | 结果 |
|---|---|
| 全屏识别 | 24/24 |
| 生命周期 | 26/26 |
| SelfWindow | 27/27 |
| 场景分类 | 52/52，2 项环境跳过 |
| 学习计时 | 79/79，1 项环境跳过 |
| 学习面板 | 49/49 |
| 原生 IPC | 35/35 |
| UI 精修与联动 | 7/7 |

环境跳过仍是真实锁屏、睡眠和独占全屏注入项，未改为 PASS。

两次已复测的非功能性抖动如实记录：

- 动画套件有一次独立重跑在 `Sleep face after hold release` 超时，随后 24/24 通过；最终记录为通过。
- SelfWindow 首轮受无人值守桌面焦点限制为 25/26，补齐焦点后重跑 27/27 通过。

### Rust

```text
cargo test
167 unit + 14 persistence_regression + 4 whitelist_recognition
```

持久化与 SQLite 行为未回归，Day 3 `RestartGate` 语义未修改。

## 10. 性能与兼容性

- 未新增 GLB 资产
- 未修改 V2 Final 模型、骨骼和蒙皮权重
- 未增加 Rust 高频轮询
- 未改动学习计时与 SQLite 持久化逻辑
- 未改动 Day 3 `RestartGate`
- 未修改 WebView2 沙箱诊断配置
- 行为调度只在既有 `requestAnimationFrame` 中推进
- 页面卸载时取消 RAF 并 `dispose()` Scheduler

## 11. WebView2 阻塞记录

正常沙箱仍为白屏：页面不导航、无 renderer 子进程。`--gpu-fallback` / `--debug-port` 的诊断兜底仍是验收运行使用的工作路径。

本轮没有把该问题标记为修复，也没有修改诊断配置。实际桌面截图的启动命令为：

```powershell
cargo run -- --gpu-fallback
```

## 12. 修改文件

核心源码：

- `desktop-companion/src/behavior/{policy,scheduler,arbiter,director,emotionController,messages,clock,random,config}.ts`
- `desktop-companion/src/App.vue`
- `desktop-companion/src/components/AvatarStage.vue`
- `desktop-companion/src/awareness/client.ts`
- `desktop-companion/src/awareness/types.ts`
- `desktop-companion/src-tauri/src/context/ipc.rs`
- `desktop-companion/package.json`
- `desktop-companion/tsconfig.json`

测试与产物：

- `desktop-companion/tests/behavior-regression.mjs`
- `desktop-companion/tests/behavior-live-check.mjs`
- `desktop-companion/tests/behavior-timeline.mjs`
- `desktop-companion/tests/animation-e2e.mjs`
- `desktop-companion/tests/artifacts/v04-day5/`
- `docs/context-awareness-day5.md`

## 13. 停止点

Day 5 到此停止，等待人工验收。

本轮未接入 ASR、LLM、TTS，未执行 Day 6。
