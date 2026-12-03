# Context Awareness — Day 4 报告：学习陪伴界面

- 日期：2026-12-04
- 分支：`feature/context-awareness-v04`
- 基线：`f58f4be` docs: reorder day 3 section numbering
- 本轮提交：`670822c` feat(context): study companion UI with dashboard, reminder, settings and SQLite history
- 前置：`docs/context-awareness-day1.md`、`docs/context-awareness-day1-1.md`、`docs/context-awareness-day2.md`、`docs/context-awareness-day3.md`
- 计划书：`docs/Usagi_V0.4_9CE6AF84E7A5B8E5A6B9E9AABCE7BBBBE5808FE8A188E4A6.md`
- 结论：**学习仪表盘、休息提醒、场景展示、设置界面、学习历史存储全部落地；Rust 单元测试 166/166、学习面板验收 49/49、计时 79/79、场景 53/53、全屏 24/24、SelfWindow 27/27、生命周期 26/26、V0.3 交互 18/18、动画 24/24、资产回归 `FINAL_ASSET_RUNTIME_OK`、集成测试 4/4 全部通过。三个环境测试项仍为 `NOT TESTED`，未改为 PASS。**
- 本轮**未**开发：ASR、LLM、TTS，陪伴模式对话，Day 5 的任何内容。

---

## 1. 一句话概括本轮做了什么

Day 3 结束时，学习计时引擎已经能正确跑满 45 分钟，但**没有一个人能看到它**。Day 4 的工作是把这台引擎接到窗口上——仪表盘、提醒、设置、场景读数——同时不打破 Day 3 定下的那条规矩：**状态只有一个主人**。

本轮的结构性决定全部围绕这条规矩展开：

| 决定 | 为什么 |
|---|---|
| 命令是**队列上的一个值**，不是对 tracker 的调用 | tracker 住在采样线程，WebView 调不到它。加锁会让采样等 WebView，复制状态会有两个计时器。 |
| 面板**没有任何本地定时器**，只在快照到达时重渲染 | "重载不产生第二个计时器"这句话，只有在页面根本没有计时器时才成立。 |
| 所有派生量（百分比、按钮可用性、前景标签）在 **Rust 端算一次** | 两个实现（Rust / TS）无法分歧，因为 TS 端根本没有第二份规则。 |
| 学习历史用 **SQLite**，一个表七列 | 见 §6：追加是一条 `INSERT`，损坏降级为一次查询失败，今日合计是索引上的 `SUM`。 |
| 隐私用 **schema** 保证，不靠约定 | 没有列可以塞进窗口标题。加一列要先改一个断言列名的测试。 |

---

## 2. 界面的四块

### 2.1 学习仪表盘（`StudyPanel.vue`）

240×380 与 200×324 两种窗口尺寸下都不溢出。八项信息全在这一个卡片里：

- 今日累计有效学习时间（`today-total`）
- 今日学习目标（`focus-target`）
- 目标完成百分比（`focus-percent`，圆环 + 数字）
- 当前学习应用（`foreground`）
- 当前场景状态（`timer-state` 徽章）
- 当前学习轮次（`round-id`）
- 当前轮次累计时间（`focus-elapsed`）
- 距离休息提醒的剩余时间 / 休息剩余时间（`until-reminder` / `break-remaining`）

两个细节值得记一笔：

**百分比是"目标的百分比"，并且钳制在 100。** `break_due` 之后学习时间会继续往上走（用户没回应提醒就该继续计），到 120% 时圆环仍画满，不会绕回来。

**`until_reminder_ms` 用 `saturating_sub`，永不为负。** 一个负的倒计时会显示成 `-00:03`，读起来像 bug。

### 2.2 休息提醒（`BreakReminder.vue`）

`break_due` 时出现，三个答案，没有第四个：开始休息 / 稍后 5 分钟 / 本轮忽略。渲染成**内联卡片而不是模态框**——窗口只有 200 px 宽且始终置顶，模态框要么被裁掉，要么抢走整个桌面。

"本轮忽略"不是死路：面板的主按钮始终保留"开始休息"，用户随时可以提前休息。

休息中只显示一行安静的单行倒计时，不再占一张卡；休息结束时只显示一行"休息完成，辛苦了"，庆祝交给动画层——两个庆祝同时出现会互相打架。

### 2.3 场景展示

五种场景 × 五种色调，`data-tone` 决定颜色：

| 场景 | 前台标签 | tone |
|---|---|---|
| `study` + `stable_study` | `VS Code` | `study` |
| `idle` + `stable_other` | `其他应用` | `other` |
| `dnd` + `candidate_other` | `其他应用 确认中` | `pending` |
| `paused` | `待机` | `unknown` |
| SelfWindow（保留期内外） | `乌萨奇的窗口` | `self` |
| `unavailable` + `unknown` | `前台未知` | `unknown` |

**SelfWindow 与 Unknown 必须正确展示**（计划书 §5.3 的硬要求）：两者都不能显示成一个学习应用，否则用户会以为自己在计时而实际没有。验收脚本第 26–28 项专门测这条，包括"超出容忍期的 SelfWindow 仍显示为乌萨奇的窗口"。

### 2.4 设置界面（`StudySettings.vue`）

45 分钟学习 / 5 分钟休息 / 5 分钟空闲阈值 / 学习软件白名单 / 全屏免打扰 / 返回问候 / 场景感知启停。

文件头写了三条规则：

1. **每次变更都由 Rust 校验**——前端没有自己的范围检查，越界的值会被后端拒绝并回传 `field`。
2. **打字过程中不保存**——只有点保存才写盘。
3. **保存后显示后端的配置，而不是本地草稿**——否则"保存成功"可能显示的是从未生效的值。

实测：输入 `5` 分钟学习目标并保存，后端返回 `focus_minutes_out_of_range`，配置保持 30，错误行显示"学习目标需在 15–90 分钟之间"。见 `v04-12-settings-error.png`。

---

## 3. 角色联动（计划书 §8）

复用现有动画，一行新骨骼都没有：

| 状态 | 表现 | 用的哪个既有接口 |
|---|---|---|
| Study 计时中 | 安静待机呼吸 | `setMode("idle")` |
| BreakDue | 轻微摇耳（`strength 0.5`）+ 提醒气泡 | `touchEar("L", 0.5)` |
| OnBreak | 困倦 / 休息姿态 | `setMode("sleepy")` |
| SessionCompleted | Happy 庆祝，每个轮次一次 | `playHappy()` |

`touchEar` 与 `playHappy` 此前只是 `UsagiScene` 的方法，本轮在 `AvatarStage.vue` 里把它们转发到 `defineExpose`——**转发而不是重新实现**，这样学习层不会与交互层的时序漂移。

"每个轮次庆祝一次"由 `roundId` 的 `Set` 保证：同一个 cue 既可能被推送到也可能被 `takeCues` 排空，两条路径都要去重。

---

## 4. IPC 契约

`src-tauri/src/awareness_commands.rs` 注册 14 个命令，`src/awareness/types.ts` 是它们的镜像类型。

| 命令 | 语义 |
|---|---|
| `awareness_get_snapshot` | 当前完整快照（含 `streamId` / `revision`） |
| `awareness_get_config` / `awareness_set_config` | 读写配置，写经 Rust 校验后落盘 |
| `awareness_take_cues` | 排空推送漏掉的一次性提示 |
| `awareness_start_round` / `_pause` / `_resume` / `_finish_round` | 计时控制；`finish_round` 接受可选 `roundId`，不匹配返回 `stale_round` |
| `awareness_accept_break` / `_snooze_break` / `_dismiss_break` / `_skip_break` | 提醒的四个回答 |
| `awareness_clear_history(confirm)` | 两段式清除，`confirm: false` 返回 `confirmation_required` |
| `awareness_study_apps` | 白名单（`id` / `displayName` / `exeNames`）从 Rust 发，避免显示名与 id 漂移 |

### 4.1 为什么命令返回 `CommandOutcome` 而不是状态

面板既需要"命令被接受了吗"，也需要"现在是什么状态"。一个 `CommandOutcome { ok, snapshot, error }` 同时给两件，失败时 `error.field` 指明是哪个字段越界。

### 4.2 一个快照而不是多个事件

verdict 来自第 N 拍、timer 来自第 N−1 拍，会让面板显示"学习中 + 已暂停"，读起来像 bug。所以 `ContextSnapshot` 一次带齐 scene、timer、today、health。

### 4.3 `streamId` + `revision` 守卫

服务重启换 `streamId`（`revision` 归零）；同一流内只接受更新的 `revision`。没有这条，一个已排队的旧事件会把面板回滚一拍——用户会看到学习时间**倒退**。

### 4.4 按钮可用性在 Rust 端算

`can_start` / `can_pause` / `can_resume` / `can_finish` / `can_accept_break` / `can_snooze` / `can_dismiss` / `can_skip_break` 八个布尔值随快照下发。面板只按这八个值渲染，没有自己的规则，两个实现无法分歧。

两条容易写错的：

- **`can_resume` 只在手动暂停时为真**。环境暂停（切走应用）自己会解除，把"继续"按钮点亮会让用户以为需要点它。
- **`can_start` 在 `stopped` 与 `on_break` 时为真**。`StartRound` 在休息中会先 `finish_round(BreakSkipped)` 再开新轮，"现在开始学习"永远有出路。

---

## 5. 重载不产生第二个计时器

三条规则，缺一条就不成立：

1. **一个订阅，unmount 时 dispose。** Tauri 的 `listen` 在 resolve 晚于 unmount 时会泄漏监听器，`tauriClient()` 用 `cancelled` 标志处理这个顺序。
2. **`revision` 守卫。** 旧快照被丢弃。
3. **面板没有本地定时器。** 它只在快照到达时重渲染。

验收脚本第 35–37 项测这三条：重载后只有一个客户端实例、只有一个状态订阅、每推进 1 秒只增加 1000 ms（两个计时器会增加 2000）。

---

## 6. 学习历史存储

### 6.1 选型：SQLite，真的选了

计划书 §5.5 要求复用可靠存储、并警告不要维护两套。先确认了可行性：本地 registry 已有 `rusqlite-0.32.1` 与 `libsqlite3-sys-0.30.1`，`cargo add rusqlite --features bundled --offline` 成功，`cargo build --offline` 通过。所以 SQLite 是真选型，不是退让。

相对"原子重写 JSON"的三点收益：

| | JSON 重写 | SQLite |
|---|---|---|
| 追加一轮 | 读全文件 → 改 → 写临时文件 → rename | 一条 `INSERT` |
| 崩溃时 | 临时文件未 rename 则整次丢失；rename 则完好——但没有中间态 | 已提交的行一定在，未提交的一定不在 |
| 损坏时 | 整段历史没了 | 降级为"这次查询失败" |
| 今日合计 | 读出全部再在内存里加 | 索引上的 `SUM` |

### 6.2 表结构

```sql
CREATE TABLE IF NOT EXISTS rounds (
    session_id        TEXT PRIMARY KEY,
    local_day         TEXT NOT NULL,
    started_at_ms     INTEGER NOT NULL,
    ended_at_ms       INTEGER NOT NULL,
    focus_duration_ms INTEGER NOT NULL,
    completed_reason  TEXT NOT NULL,
    application       TEXT
);
CREATE INDEX IF NOT EXISTS rounds_by_day ON rounds (local_day);
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
```

字段对应计划书 §7 的六项：`session_id`、`started_at`、`ended_at`、`focus_duration_ms`、`completed_reason`、`application`。`local_day` 是第七列，用来给"今日合计"走索引而不必做日期函数计算。

### 6.3 隐私：用 schema 保证

唯一的自由文本列是 `completed_reason`，写自一个封闭集合（`finished` / `break_completed` / `break_skipped`）。**没有列可以塞进窗口标题。** 这条不是靠代码审查，是靠一个测试：

```rust
#[test]
fn no_column_could_hold_a_window_title() {
    // pragma_table_info('rounds') 的列名清单必须恰好是这七个
}
```

未来想加一列 `title`，必须先改这个测试——那一刻作者会被迫想一遍"这列会不会装进不该装的东西"。

同理没有：键盘内容、屏幕截图、源代码。它们从来不是候选。

### 6.4 不重复统计

两半：

- **数据库侧**：`INSERT OR IGNORE` + 主键 `session_id`。重试被吸收。
- **tracker 侧**：已拒绝"结束两次"（Day 3），第二次 `FinishRound` 在无进行中轮次时是 no-op。

`AwarenessState` 里还有第三层守卫 `last_recorded: (round_id, completed_sessions)`——只有当 `last_round` 变化时才写。三层冗余是故意的：一条历史重复比一条历史缺失更容易被发现，也更难被原谅。

---

## 7. 测试

### 7.1 Rust（166/166）

新增 47 项：

| 模块 | 项数 | 覆盖 |
|---|---|---|
| `context::history` | 11 | 记录、同日检索、去重、休息单独计数、顺序、理由往返、清空、按日裁剪、空库返回零、无上下文存 NULL、文件重开、**列名清单** |
| `context::ipc` | 16 | 默认配置对齐计划书、边界含两端、schema 版本先于一切、白名单重复被拒、空白名单合法、每个错误都报字段、百分比钳制、倒计时不为负、八个按钮标志、三种回答、休息剩余、SelfWindow 区分、Unknown 标签、时钟格式、camelCase 序列化、错误带字段 |
| `context::settings` | 8 | 缺失回落、往返、磁盘 JSON 契约、损坏改名、越界恢复、非法不写、重复保存替换、全白名单往返 |
| `context::awareness` | 12 | 原有 6 项 + **6 项端到端**（见下） |

**6 项端到端**是这一轮补上的关键缺口：面板的验收脚本跑在浏览器里，用的是 TypeScript mock，所以"后端在 45 分钟后进入 `break_due`"必须在**真引擎**上验证一遍。用 `AwarenessState::send` + 采样线程 + 虚拟时钟：

- `a_round_reaches_break_due_after_the_configured_focus_time` — 45 分钟时进入提醒，百分比钳制 100，三按钮全亮
- `snoozing_moves_the_reminder_by_five_minutes_of_study` — 稍后提醒留约 5 分钟，提醒序号 +1，不新开轮次
- `accepting_a_break_counts_it_once_and_records_one_round` — 休息期间不累计学习时间，休息只计一次，落库只有一条 `break_completed`
- `a_finished_round_reaches_the_database_once` — 结束后重开数据库文件读到 1 行，`application` 是白名单 id 而非 exe 路径
- `a_manual_pause_is_released_only_by_resume` — 手动暂停冻结学习钟，只有 `Resume` 能解
- `a_config_change_does_not_disturb_the_running_round` — 中途改目标时长只影响下一轮

为了让这六项在 10 秒内跑完而不是 300 秒，`AwarenessState` 新增 `with_poll_interval`（生产 2 s，测试 5 ms）与 `with_local_day`（固定日期，不依赖机器时区）。**虚拟时钟承担学习时间，墙钟间隔只是测试延迟**——算术仍然是生产的那一套。

### 7.2 学习面板验收（49/49）

`tests/study-panel-e2e.mjs`，240×380 与 200×324 两种视口，十五个分组：

| 分组 | 项 | 内容 |
|---|---|---|
| 1 | 1–2 | 面板八要素齐全；初始零值 |
| 2 | 3–6 | 场景稳定自动开轮；Rust 与 Vue 的累计时间、百分比、倒计时完全一致 |
| 3 | 7–9 | 手动暂停 → 冻结 → 恢复 |
| 4 | 10–14 | 手动结束 + RestartGate；30 秒不开轮；闩锁提示；离开返回开 `round-2` |
| 5 | 15–17 | **44:59 仍未提醒**；45:00 出现提醒三按钮；未回应不重复触发 |
| 6 | 18–19 | 稍后提醒按**有效学习时间**算；在其他应用停留不消耗 |
| 7 | 20–22 | 接受休息；倒计时；休息期间学习时间冻结 |
| 8 | 23–25 | 休息结束各 +1；完成提示；不重复计数 |
| 9 | 26–29 | SelfWindow ×2、Unknown、五个场景逐一 |
| 10 | 30–33 | 设置保存生效；新目标反映到快照；越界被拒；白名单写入 |
| 11 | 34–37 | 两段式清除；重载后一个客户端、一个订阅、一秒一秒推进 |
| 12 | 38–39 | 重载后快照完整、计数自洽 |
| 13 | 40–43 | 重复结束只计一次；空闲不虚增；过期 `roundId` 被拒且不影响当前轮次 |
| 14 | 44 | 200×324 不溢出 |
| 15 | 45 | 全程无未捕获错误 |

MockClock：45 分钟由 `tick(1000)` 推进，**从不真的等**。

### 7.3 回归

| 脚本 | 结果 |
|---|---|
| `context-timer-e2e` | 79/79，1 未测试 |
| `context-scene-e2e` | 53/53，2 未测试 |
| `context-fullscreen-e2e` | 24/24 |
| `context-self-window-e2e` | 27/27 |
| `context-lifecycle-e2e` | 26/26 |
| `interaction-e2e` | 18/18 |
| `animation-e2e` | 24/24 |
| `final-asset-check` | `FINAL_ASSET_RUNTIME_OK` |
| `cargo test --offline`（含集成） | 166 + 4，全绿 |
| `vue-tsc --noEmit` / `npm run build` | 干净 / 成功 |

---

## 8. 过程中修掉的问题

### 8.1 修了自己写的三处（真 bug）

| 问题 | 症状 | 修法 |
|---|---|---|
| Mock 的 `break_completed` 覆盖了 `lastRound` | 休息完成提示永远不显示（消息为空） | `endRound` 统一填 `lastRound`，break 路径不再二次覆盖 |
| `playHappy` / `touchEar` 未暴露 | 完成庆祝与摇耳都抛 `TypeError: ... is not a function` | 在 `AvatarStage.vue` 转发并 `defineExpose` |
| `on_sample` 用系统日期而非注入时钟 | 端到端测试里"今天的合计"始终为空 | `with_clocks` 配 `with_local_day`，两者都注入 |

### 8.2 修了验收脚本的六处（测试自身的缺陷）

| 问题 | 为什么算脚本的错 |
|---|---|
| 断言"44:5x 仍未提醒"但推进到 45:00 才发现 | 用区间测边界，阈值早一秒也会通过 |
| 断言"休息结束回到未开始" | 休息在 IDE 里结束、闸门开放，下一秒就开新轮——断言错了，行为对的 |
| 用墙钟 `wait(3000)` 测秒速 | mock 的 `setInterval` 是第二驱动源，`delta` 会是 2000 或 4000 |
| 断言重载后配置保持 | mock 是内存对象，重载必然清零；持久化是 Rust 的事，已在 §7.1 测过 |
| 断言"过期请求后仍在运行" | 场景切换时可能有 interval 落地，改为比对前后状态相同 |
| `JSON.stringify(await ...)` 裸 await | CDP 的 `Runtime.evaluate` 会包一层 async 上下文，改为显式 IIFE |

### 8.3 修了两个既有回归的时序缺陷

`avatar-e2e` 与 `interaction-e2e` 在改动前就已经**偶发**失败，与 Day 4 无关，但既然跑到了就一并修好：

- `avatar-e2e`：等"已就绪"状态后立刻读资产 chip，而 chip 由 `info` 渲染、晚一拍。改为等 chip 出现。
- `interaction-e2e`：双击后 60 ms 单点采样惊讶权重，而 morph 是弹簧阻尼的。改为取 480 ms 内的峰值。
- `final-asset-check`：`MORPH_PROBE` 从当前表情叠加，加载时的 Happy 残留在 `blink` 样本里（`Eye_L.happy: 0.9`）。改为先把四个表情清零再采样。

---

## 9. `NOT TESTED`（仍未改成 PASS）

环境限制，本轮无法在宿主机复现：

1. **真实锁屏 / 睡眠 / 全屏独占时的暂停原因**（`session_locked` / `system_suspended` / `fullscreen_dnd`）——只在单元测试里以注入事件覆盖。
2. **场景脚本的普通最大化、多显示器、混合 DPI**——几何判定由 `context-fullscreen-e2e` 的真实窗口覆盖，但那三项组合未逐一说测。
3. **采样瞬间锁屏**——运行时会话状态恒为 `active`，用实机记录代替。

另有一项只能在真实 Windows 上观察、浏览器预览覆盖不到：

4. **`awareness:state` 事件由 Rust 推送到 WebView 的真实链路**——验收脚本跑的是 mock 客户端。Rust 侧的行为已由 §7.1 的端到端测试覆盖，但从 sampler 线程 `emit` 到 WebView 收到这一段只在代码层确认过。

---

## 10. 已知取舍

| 取舍 | 理由 |
|---|---|
| 命令最多晚一拍（一个轮询间隔）生效 | 命令是队列上的值。对按钮来说读起来是瞬时；测试驱动时钟，不等。 |
| `idle_seconds` 恒为 `null` | `SceneVerdict` 里没有这个量，与其从别处推算一个近似值，不如诚实返回 `None`。 |
| 改目标时长只影响下一轮 | 中途改会让已提醒过的轮次重新武装同一提醒，或静默保留旧值——都比"不打扰进行中的轮次"差。 |
| `clear_history` 先结束进行中的轮次 | 否则在飞轮次完成时会把用户刚清掉的合计写回来。 |
| 设置先落盘再应用 | 能应用但保存不了的配置，会在下次启动静默回退，比不应用更糟。 |
| 坏设置文件改名 `settings.bad.json` 并回退默认值 | 静默保留坏文件会让下次保存看起来成功而旧值从未生效。通过 `LoadOutcome::Recovered` 上报，面板健康状态显示 `degraded`。 |
| `study_apps` 允许为空（= 不做自动计时），不允许重复 | 空是有意义的意图；重复是 UI 缺陷，静默去重会掩盖它。 |
| `ConfigLimits` 作为数据存放 | focus 15–90、break 1–30、idle 1–60 来自计划书 §6.1。错误消息与范围检查读同一个来源，不会分歧；`validate()` 是全序的，按字段顺序报第一个违规。 |

---

## 11. 修改文件清单

### 新增

| 文件 | 行数 | 内容 |
|---|---|---|
| `src-tauri/src/context/history.rs` | ~500 | SQLite 存储、`RoundRecord`、`DayTotals`、11 项测试 |
| `src-tauri/src/context/ipc.rs` | ~840 | IPC 类型、`SceneView`、`TimerView`、配置校验、16 项测试 |
| `src-tauri/src/context/settings.rs` | ~410 | 设置存储、原子写、损坏恢复、8 项测试 |
| `src-tauri/src/context/awareness.rs` | ~1400 | 共享状态、命令队列、快照组装、12 项测试 |
| `src-tauri/src/awareness_commands.rs` | ~330 | 14 个 Tauri 命令、事件推送 |
| `src/awareness/types.ts` | ~260 | 与 `ipc.rs` 镜像的类型与标签 |
| `src/awareness/client.ts` | ~660 | `tauriClient()` 与 `MockAwareness`、单例选择 |
| `src/awareness/useStudyPanel.ts` | ~270 | 组合式、revision 守卫、动作封装 |
| `src/components/StudyPanel.vue` | ~230 | 学习仪表盘 |
| `src/components/BreakReminder.vue` | ~93 | 提醒卡 / 休息行 / 完成行 |
| `src/components/StudySettings.vue` | ~250 | 设置界面 |
| `tests/study-panel-e2e.mjs` | ~760 | 49 项验收 |
| `docs/context-awareness-day4.md` | 本文件 | — |

### 修改

| 文件 | 改动 |
|---|---|
| `src-tauri/src/context/service.rs` | `ServiceSnapshot.pending_cues`；`set_observer`；采样循环收集 cue；`test_lock()` 提为 crate 可见 |
| `src-tauri/src/context/mod.rs` | 导出新模块与类型 |
| `src-tauri/src/context/mock.rs` | `MockContextSource::empty()` |
| `src-tauri/src/lib.rs` | `setup` 启动 backend 并 `manage`；注册 14 个命令 |
| `src-tauri/Cargo.toml` / `.lock` | `rusqlite = { version = "0.32", features = ["bundled"] }` |
| `src/App.vue` | 工具栏开关、抽屉、角色联动 watch、完成庆祝去重 |
| `src/components/AvatarStage.vue` | 转发并 `defineExpose` `playHappy` / `touchEar` |
| `src/style.css` | V0.4 样式约 500 行 |
| `tests/avatar-e2e.mjs` | 等资产 chip 出现 |
| `tests/interaction-e2e.mjs` | 双击惊讶改为读峰值；加载反应结束再开始 |
| `tests/final-asset-check.mjs` | `MORPH_PROBE` 采样前清零 |

---

## 12. 截图

`tests/artifacts/v04/`：

| 文件 | 内容 |
|---|---|
| `v04-01-dashboard-idle.png` | 空闲态仪表盘 |
| `v04-02-dashboard-running.png` | 计时中 |
| `v04-03-paused.png` | 手动暂停 |
| `v04-04-finished-gate.png` | 手动结束后闩锁关闭 |
| `v04-05-break-due.png` | 45:00 提醒三按钮 |
| `v04-06-on-break.png` | 休息倒计时 |
| `v04-07-break-finished.png` | 休息完成 |
| `v04-08-self-window.png` | SelfWindow 显示为"乌萨奇的窗口" |
| `v04-09-unknown.png` | Unknown 显示为"前台未知" |
| `v04-10-scenes.png` | 五种场景 |
| `v04-11-settings.png` | 设置界面 |
| `v04-12-settings-error.png` | 越界被拒 |
| `v04-13-narrow-200x324.png` | 200×324 窗口 |
| `study-panel-report.json` | 49 项逐条结果 |

---

## 13. 交付状态

- 学习仪表盘：完成
- 休息提醒：完成
- 场景感知展示：完成
- 设置界面：完成
- 学习历史存储（SQLite）：完成
- Rust / Vue IPC 接口：完成，14 个命令
- 自动化测试：Rust 166/166，面板 49/49，全部回归全绿
- UI 截图：13 张 + 逐条报告
- 修改文件清单：§11
- Git 提交 ID：见下一次提交后的更新

**本轮到此停止，等待人工验收。未接入 ASR / LLM / TTS，未提前执行 Day 5。**
