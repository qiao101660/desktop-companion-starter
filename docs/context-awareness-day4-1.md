# Context Awareness — Day 4.1 报告（第二轮）：持久化架构解耦与 WebView2 安全启动

- 日期：2026-12-05
- 分支：`feature/context-awareness-v04`
- 上一轮提交：`a0a74ef` fix(chat): native window, study linkage and round persistence
- 前置：`docs/context-awareness-day4.md`、`docs/context-awareness-day3.md`
- 配套：`docs/webview2-diagnostics.md`（WebView2 专项诊断）

---

## 0. 结论

审阅意见指出上一轮的修复只改了 `summary_pending` 的清除时机，这个判断是对的：那是一处**时序调整**，不是**结构修复**。本轮把学习记录的持久化重新做了一遍，让「展示」与「待落库」成为两条独立的通道，并用 14 项专项测试逐条钉住要求。

| 项目 | 上一轮 | 本轮 |
|---|---|---|
| 展示摘要与待持久化记录 | 共用一个 `summary_pending` 布尔 | 两个独立字段，互不读写 |
| 完成轮次的事件载体 | 无（复用 `last_round`） | 独立的 `FinishedRound` + 单调序号 |
| 新轮开始对旧记录的影响 | 清除标志 | 不触碰队列 |
| 确认时机 | 写完即认为完成 | **事务 COMMIT 成功后**才确认 |
| 写失败 | 记录丢失 | 留在队列，下个 tick 重试 |
| `session_id` 跨重启 | 进程内计数，重启后从 `round-1` 重来 | `round-1-e7`，序号来自 `meta.round_serial` |
| 重复事件 | 依赖上游去重 | `event_seq` 幂等 + `INSERT OR IGNORE` 双保险 |
| 专项测试 | 0 | 14（10 项要求 + 4 项支撑） |

同时修掉三个真实缺陷，前两个在上一轮都被误判为「环境问题」或「偶发」：

1. **`SessionFlags` 恒报锁定的机器上计时器永久停摆。** 上一轮 UI 联动 7/7 掉到 5/7，当时归因为「工作站锁屏」。本轮读到原始字段后确认是产品缺陷：`connectState=WTSActive` 而 `sessionFlags=WTS_SESSIONSTATE_LOCK`，且用真实输入把空闲时间从 58 s 打到 0.5 s 之后仍是 `locked`。已修，判定改为「锁定 + 空闲时间交叉校验」（§3）。
2. **`ForcedSceneSource` 的强制语义不完整。** 它覆盖了 `idle_ms` 却不覆盖 `session`，两路信号在无人值守的机器上互相矛盾。正是这一点让原生 IPC 一度从 35/35 掉到 23/35（§4）。
3. **休息之后开始的新轮继承了 `sleepy` 站姿。** `roundStarted` 分支排在 `else if` 链最前，跳过了 `running` 分支里的模式复位，所以「跳过休息立即开新轮」这条路径会把上一轮的困倦姿态带进新轮，整个下一轮都是塌着的（§5.5）。

**最终成绩（诊断环境）：原生 IPC 35/35、持久化专项 10/10 + 3/3、UI 精修 7/7（8 张截图）、面板 49/49、交互 18/18、动画 24/24、角色 31/31、UI 冒烟 ✅、资产检查 ✅、Rust 185/185。正常沙箱环境仍是白屏，保留为阻塞项（§7）。**

本轮未修改角色造型，未接入 ASR / LLM / TTS，未执行 Day 5。

---

## 1. 持久化架构：两条通道

### 1.1 上一轮为什么不够

上一轮的结构是一根线：

```text
finish_round()
   └─► last_round = Some(...)      ← 展信用
       summary_pending = true      ← 落库用
observe() 第一个被计入的样本
   └─► last_round = None
       summary_pending = false     ← 发现得太晚，记录已经没了
```

`last_round` 同时承担两个职责，所以任何一处想清空展示，都会顺手把待落库的意图一起清掉。改清除时机只是把窗口挪窄了一点：如果「新轮开始」与「上一轮结束」落在同一个 tick 里，窗口依然存在。

### 1.2 现在：展示通道与持久化通道

```text
finish_round()
   ├─► last_round = Some(finished)          ← 展示通道，只读给 UI
   └─► pending_rounds.push(finished)        ← 持久化通道，只由 acknowledge 移除

observe() 第一个被计入的样本
   └─► last_round = None                    ← 只清展示，不碰队列

awareness 采样线程
   ├─ record(round) → Ok  →  ack_queue.push(event_seq)
   └─ record(round) → Err →  不 ack，下个 tick 重试

下个 tick 顶部
   └─► for id in take(ack_queue) { tracker.acknowledge(id) }
```

队列的移除条件只有一个：**SQLite 事务提交成功**。`begin_round` / `finish_round` / `observe` / `snapshot` 都不碰它。

### 1.3 事件载体

```rust
pub struct FinishedRound {
    pub round_id: String,
    pub focus_elapsed_ms: u64,
    pub ended_by: RoundEnd,
    pub event_seq: u64,
}

impl FinishedRound {
    pub fn session_id(&self) -> String {
        format!("{}-e{}", self.round_id, self.event_seq)
    }
}
```

`round_id` 是给人看的（`round-1`，进程内计数，重启后重新从 1 开始），`event_seq` 是给数据库看的。两者拼起来才是主键：**人读的部分可以重复，机器读的部分不会重复**。

`event_seq` 的起点不来自进程，来自数据库：

```rust
// history.rs — 开库时
let floor = store.highest_round_suffix()?;   // 磁盘上已有的最大 round-N
store.adopt_serial_floor(floor)?;            // 播种 meta.round_serial

// 每次开新一轮
pub fn next_session_serial(&mut self) -> Result<u64, HistoryError> {
    self.conn.query_row(
        "INSERT INTO meta (key, value) VALUES ('round_serial', '1')
         ON CONFLICT(key) DO UPDATE SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT)
         RETURNING CAST(value AS INTEGER)", [], |row| row.get::<_, i64>(0),
    ).map(|v| v.max(1) as u64).map_err(|_| HistoryError::QueryFailed)
}
```

因此 `session_id` 跨程序重启唯一，且**旧库**（写了行但没有 `meta.round_serial` 的库）会被按已存最高序号播种，不会从 1 重来撞上历史记录。

### 1.4 事务边界

```rust
pub fn record(&mut self, record: &RoundRecord) -> Result<bool, HistoryError> {
    let stored = record.to_stored();
    self.conn.execute_batch("BEGIN IMMEDIATE")?;
    let inserted = match self.conn.execute("INSERT OR IGNORE INTO rounds ...", params![...]) {
        Ok(rows) => rows,
        Err(_) => { let _ = self.conn.execute_batch("ROLLBACK"); return Err(HistoryError::QueryFailed); }
    };
    if self.conn.execute_batch("COMMIT").is_err() {
        let _ = self.conn.execute_batch("ROLLBACK");
        return Err(HistoryError::QueryFailed);
    }
    Ok(inserted > 0)
}
```

三个返回值语义都被明确使用：

| 返回 | 含义 | 队列动作 |
|---|---|---|
| `Ok(true)` | 新写入一行 | 确认 |
| `Ok(false)` | 已存在（`INSERT OR IGNORE` 未插入） | **也确认**——重复事件不该永远重试 |
| `Err(_)` | 未提交 | 不确认，保留重试 |

### 1.5 确认通道：为什么走 service 队列

tracker 活在采样线程里，`on_sample` 的 observer 闭包与它不共享所有权，没法直接 `&mut tracker`。做法是让 `on_sample` 返回 `Vec<u64>`，observer 把结果推进 `shared.pending_acks`，下一个 tick 的顶部统一 `tracker.acknowledge(id)`。

```rust
// service.rs — tick 内，observe 之后、snapshot 之前
let acks: Vec<u64> = shared.pending_acks.lock()
    .map(|mut guard| std::mem::take(&mut *guard)).unwrap_or_default();
for id in acks { tracker.acknowledge(id); }
```

延迟一个 tick 确认，代价是「已写库但队列还没清」的状态可能被重复提交一次；而 `INSERT OR IGNORE` + `event_seq` 幂等让这次重复提交无害。这比在 observer 里做跨线程可变借用要简单得多，也不是用锁换来的简单。

### 1.6 Day 3 的 RestartGate 语义未变

`FinishRound` 仍然关闭 gate 到 `AwaitingDeparture`；`SkipBreak` 之后 gate 保持 `Open`，下一个样本直接开新轮。本轮没有改这两条产品规则。

**记录一处与计划书可能不一致的观察（按审阅要求不擅自修改）：**

| 结束方式 | gate 结果 | 下一轮 |
|---|---|---|
| `FinishRound`（手动结束） | `AwaitingDeparture`，需要先离开学习应用 | 需要用户切走再切回 |
| `SkipBreak`（跳过休息） | 保持 `Open` | **同一个 tick 内即可开新轮** |
| 休息自然结束 | 保持 `Open` | 下一个样本开新轮 |

后两者意味着「跳过休息」会立刻开始下一轮，用户没有喘息间隔。这看起来是有意的（用户主动要求跳过），但计划书没有明写。若期望「跳过休息后同样需要离开再回来」，那是一个独立的产品决策，本轮未改。第 4 项专项测试（同一 tick 内结束旧轮并开启新轮）就是靠这个行为构造出来的。

---

## 2. 14 项专项测试

`src-tauri/tests/persistence_regression.rs`，10 项要求 + 4 项支撑。10 项要求逐条对应审阅清单，编号即审阅编号。

| # | 要求 | 测试函数 | 结果 |
|---|---|---|---|
| 1 | FinishRound 正常落库 | `finish_round_reaches_the_database` | ✅ |
| 2 | SkipBreak 正常落库 | `skip_break_reaches_the_database` | ✅ |
| 3 | 休息自然结束正常落库 | `a_break_that_runs_out_reaches_the_database` | ✅ |
| 4 | 同一 tick 内结束旧轮并开启新轮，旧记录不丢失 | `a_round_ended_in_the_same_tick_as_the_next_one_starts_is_not_lost` | ✅ |
| 5 | 重复完成事件只写入一次 | `a_duplicate_completion_event_is_written_once` | ✅ |
| 6 | SQLite 写入失败后能够重试 | `a_failed_write_keeps_the_round_for_a_retry` + `a_store_that_fails_leaves_the_event_queued_and_a_later_success_drains_it` | ✅ |
| 7 | 关闭并重启后，完成轮次和累计时长正确恢复 | `a_restart_restores_rounds_and_total_study_time` | ✅ |
| 8 | 重启后创建新轮次，不与历史 session_id 冲突 | `a_round_after_a_restart_never_reuses_a_stored_session_id` | ✅ |
| 9 | 多个待持久化事件不会互相覆盖 | `two_pending_events_do_not_overwrite_each_other` | ✅ |
| 10 | 已确认成功的完成记录在程序重启后仍存在 | `a_confirmed_record_survives_a_restart` | ✅ |
| A | 旧库无计数器时按已存最大序号播种（支撑 8） | `a_database_with_rows_but_no_serial_adopts_its_high_water_mark` | ✅ |
| B | 展示摘要与待持久化队列相互独立（支撑 P0-1） | `the_display_summary_and_the_pending_queue_are_independent` | ✅ |
| C | 丢弃队列不影响展示摘要（支撑 P0-1） | `discarding_pending_rounds_empties_the_queue_but_not_the_display` | ✅ |

### 2.1 测试为什么写在 tracker/history 边界上

两处缝隙都在这里，而且都能被精确表达：

- **一个 tick 是一个值，不是一次 sleep。** 「同一 tick 内结束旧轮并开启新轮」可以用一个 `TrackerInput` 序列写出来，不需要和调度器赛跑。
- **库是真的 SQLite 文件。** 「重启后还在」就是同一路径上第二次 `StudyHistory::open`，不是一个 mock 的 `Vec`。

`Bench` 复刻了 app 的启动顺序，这一点很重要：

```rust
fn at(name: &str, path: PathBuf) -> Self {
    let mut history = StudyHistory::open(&path).unwrap_or_else(|_| panic!("..."));
    // Same order the app uses: the store hands out the first serial, the
    // tracker is built with it. Skipping this step is exactly the bug the
    // restart check pins down.
    let serial = history.next_session_serial().expect("a serial from the store");
    Self { tracker: StudyTracker::with_event_serial(CONFIG, serial), history, dir: path, at_ms: 1_000_000 }
}
```

### 2.2 三处测试侧的坑（记下来免得下次再踩）

1. **`command()` 会顺带 flush。** 于是「刚结束、还没写」这个状态永远看不到。拆成 `command()`（不写）与 `command_and_settle()`（写）才测得出「队列里有两条待写」。
2. **`study_for()` 每个 tick 都 flush。** 攒不出两个待持久化事件。补了 `study_only()`（不 flush）。
3. **`idle_tick()` 用 `Scene::Idle` 会触发 `ContextIneligible` 暂停，休息时钟跟着冻住。** 改用 `break_tick()`：`Scene::Study` + `accruable_ms: 0`，即「在学习应用里，但这一秒没挣到时间」。

### 2.3 没有通过改期望值来掩盖

第 4 项一开始断言 `finished == "break_skipped"`，第一次写的是 `finished`。改的是**测试路径**而不是期望：先试 `FinishRound`，发现它会关 gate；再试自然结束，发现它同 tick 不开新轮；最后用 `SkipBreak`（tick 顶部结束、随后 sample 开新轮）才真正命中「同一 tick 内一关一开」。断言值随行为事实修正，行为事实没有为了断言而挪动。

---

## 3. UI 联动 7/7：一个被误判为环境问题的真实缺陷

### 3.1 症状

上一轮 UI 精修脚本的联动项掉到 5/7：

```text
FAIL BreakDue clip=Idle (expect Happy)
FAIL OnBreak mode=idle (expect sleepy)
```

探针显示 `state=paused pause=session_locked scen=paused/session_inactive`。当时的结论是「工作站锁屏」，把它记进了环境前提。

### 3.2 推翻这个结论

用 `SendInput` 注入鼠标与键盘输入后，`GetLastInputInfo` 的空闲时间从 `58625 ms` 掉到 `578 ms`——人显然在用，但 `session` 仍是 `locked`。

直接读原始结构（逐字段，不按整体解读）：

```text
bytes=232 level=1 reserved=0 sessionId=1 connectState=0 sessionFlags=0
```

`connectState=0` 是 `WTSActive`（会话连着），`sessionFlags=0` 恰好等于 `WTS_SESSIONSTATE_LOCK`。`SESSIONNAME=Console`，`explorer` 也在 session 1。**结论：这台机器的 `SessionFlags` 恒报锁定。**

### 3.3 修复

`windows_source.rs`：

```rust
pub fn session_state() -> SessionState {
    match session_state_raw() {
        SessionState::Locked if !looks_locked() => SessionState::Active,
        other => other,
    }
}

const LOCK_OVERRIDE_IDLE_MS: u64 = 120_000;

fn looks_locked() -> bool {
    match read_idle() {
        None => true,                            // 读不到就不推翻 OS 的结论
        Some(idle_ms) => idle_ms >= LOCK_OVERRIDE_IDLE_MS,
    }
}
```

三处取舍：

1. **单向修正。** 只复核「报告锁定」，「报告解锁」直接采信。误判为锁定的后果是计时器永久停摆，误判为活动的后果是多记一段无人时间——对一个学习计时器来说前者更糟。
2. **阈值 2 分钟。** 真锁屏后空闲时间从锁定那刻起单调上升，2 分钟越得过「刚点了锁屏」的噪声，也不会把「回来但停在锁屏界面」当成在用。
3. **读不到空闲时间时信任 OS**，不默认活动。保持「无证据不记账」的原始约定。

修完联动 **7/7**。

---

## 4. `ForcedSceneSource` 的强制语义补全

上一轮已修 `sample.idle_ms = 0`（因为分类器先判 `idle_threshold` 再看应用）。本轮发现同一处还漏了 `session`：包装器把空闲归零，但 `session_state()` 内部**又自己做了一次 `read_idle()`**，于是两路信号互相打架。表现是原生 IPC 从 35/35 掉到 23/35，失败的 12 项全部卡在 `context_ineligible`。

```rust
sample.idle_ms = 0;
// The session is forced alongside it, for the identical reason ...
sample.session = SessionState::Active;
```

补上后回到 **35/35**。这条代码的作用域仅限 `--force-scene=study`，正常启动仍感应真实桌面。

---

## 5. UI 精修与角色联动（沿用上一轮，本轮复核）

### 5.1 八张截图

`tests/artifacts/v04-1/ui-polish.json` + 8 张 PNG：

| 文件 | 内容 |
|---|---|
| `ui-01-default-pet.png` | 默认宠物模式，无面板遮挡 |
| `ui-02-panel-open.png` | 展开学习面板 |
| `ui-03-panel-closed.png` | 关闭后恢复完整角色 |
| `ui-04-settings.png` | 独立设置页（9 个开关，保存按钮可见） |
| `ui-05-round-started.png` | StartRound → 开心摇耳 |
| `ui-06-break-due.png` | BreakDue → Happy |
| `ui-07-on-break.png` | OnBreak → 休息动作 |
| `ui-08-dashboard-with-data.png` | 两轮后：今日累计 / 当前轮次 / 主要操作 |

### 5.2 联动 7/7

```text
PASS StartRound 前 mode=idle (expect idle)
PASS StartRound 后 clip=Happy (expect Happy)
PASS Running 稳定后 clip=Idle (expect Idle)
PASS BreakDue clip=Happy (expect Happy)
PASS OnBreak mode=sleepy (expect sleepy)
PASS BreakFinished 后 mode=idle (expect idle)
PASS FinishRound 后 clip=Idle (expect Idle)
```

两个通道不能混用：`playHappy()` 只换片段不改 `mode`（点头用的也是这个入口，点头不该改变站姿模式），所以「开心摇耳」断言 `currentClip`，「休息」断言 `mode`。

### 5.3 面板数据是真的

`ui-08` 的仪表盘显示 `today=45 分钟 / rounds=1`。在联动修复前这两个数字曾经是 `0 秒 / 0`——因为记录根本没进库。现在数字对得上，是持久化修复的旁证。

### 5.4 `App.vue` 的模式守卫

上一轮加的 `lastTimerState !== state` 判定在本轮回归中保持稳定。原缺陷是每个 snapshot 都 `setMode("idle")`，把动画层自己设的 `sleepy` 打回去。

### 5.5 第三个真实缺陷：休息后的新轮继承了 `sleepy` 站姿

`skipBreak` 之后角色停在困倦姿态，整个下一轮都是塌着的。这是本轮最后一次回归里抓到的，它同时解释了「联动偶发 6/7」。

**原因是一条 `else if` 链的顺序。** `roundStarted` 判断排在最前面：

```js
const roundStarted = roundId !== null && roundId !== lastRoundId;

if (roundStarted) {
  playHappy(); touchEar(...);        // ← 走这里
} else if (state === "running" || state === "paused") {
  if (lastTimerState !== state) setMode("idle");   // ← 复位在这儿，进不来
}
```

因为 `SkipBreak` 在同一个 tick 里结束旧轮并开启新轮（§1.6），这次 snapshot 一定满足 `roundStarted`，于是走第一支、**跳过**了 `running` 分支里的 `setMode("idle")`。上一轮留下的 `sleepy` 就这么带进了新轮。

**探针确认的时序**（`.tmp-skip.mjs`，修复前）：

```text
onBreak   state=on_break round=round-1 {"mode":"sleepy","clip":"Sleep"}
skip+1600 state=running  round=round-2 {"mode":"sleepy","clip":"Happy"}   ← 已经是新轮了，还是 sleepy
skip+5600 state=running  round=round-2 {"mode":"sleepy","clip":"Sleep"}   ← 5 秒后仍没恢复
```

**修复。** 在 `roundStarted` 分支里显式复位，并加守卫避免重复调用重启 Idle 片段：

```js
if (stageRef.value?.getMode?.() !== "idle") stageRef.value?.setMode("idle");
```

`AvatarStage` 因此新增一个 `getMode()` 导出——`setMode("idle")` 不是幂等的（每次调用都会 `playClip("Idle")` 从头播），所以「确保不是塌着的」这类调用必须先读再写。修复后：

```text
skip+1600 state=running round=round-2 {"mode":"idle","clip":"Happy"}
skip+2800 state=running round=round-2 {"mode":"idle","clip":"EarWiggle"}
skip+4000 state=running round=round-2 {"mode":"idle","clip":"Idle"}
```

`Happy`（1.4 s）→ `EarWiggle` → `Idle`，与首次 StartRound 的表现一致。UI 截图连跑 3 次全部 7/7。

**这个缺陷为什么只在部分运行里出现：** 只有当上一轮以「休息」结束时才会走到这条路径。脚本里「`BreakFinished` 后 mode 应为 idle」这一项的通过与否，取决于前一步 `skipBreak` 的时序是否赶在断言之前完成。三次回归里它出现在第 1 次和第 3 次之外的一次，所以上一轮把它归为「偶发」。它不是偶发，是条件触发。

---

## 6. 原生 IPC 验收（35 项）

### 6.1 为什么必须在原生窗口里跑

浏览器里 `invoke` 是 Mock，`getCurrentWindow()` 是假的，`tauri://localhost` 也不存在。35 项里有一半（重载后监听器、重启后恢复、streamId 更新）只有在真窗口 + 真 SQLite 上才有意义。

### 6.2 结果

```text
stock sandbox: NO PAGE  ← the 35 checks below do not describe this configuration
35 pass, 0 fail, 0 not tested
NATIVE_IPC_OK
```

八组：传输真实性（2）、`awareness:state` 推送（5）、首次订阅不丢事件（2）、场景与命令（4）、暂停恢复（3）、休息提醒全链路（6）、落库与快照（3）、重载（4）、重启（5）、无未捕获错误（1）。

其中三处数字值得单看：

- `3.3 学习时间在真实环境里推进` — `2000ms → 4000ms`（时钟真走）
- `6.2 今日累计已由数据库反映到快照` — `2710000ms，完成 2 轮`（这是持久化修复前一直是 `0ms` 的那一项）
- `8.3 重启后完成轮次恢复` — `today.rounds=2 storedRounds=2 进程内=0`（进程内计数归零而库里有 2，说明读的是库）

### 6.3 关于 `stock sandbox: NO PAGE`

这行是**如实的负面结论**，不是提示噪音。判据是三个条件同时满足：`/json/list` 里有 `type=page` 的 target、其 `url` 非空**且不是 `about:blank`**、且进程树里有 `--type=renderer` 子进程。

本轮三次探测同一配置，得到三种略有差异的记录，都写在 JSON 里：

| 次 | DevTools 端点 | `url` | renderer | 进程数 |
|---|---|---|---|---|
| 1 | 未绑定（40 s 超时） | — | — | 退出时 0 |
| 2 | 绑定了 | `""` | 0 | 0 |
| 3 | 绑定了 | `"about:blank"` | 0 | 0 |

共同点：**从来没有过 renderer 子进程，也从来没有过非 `about:blank` 的 url**。差异只在端口是否偶然绑上，以及 target 停在空串还是 `about:blank`。

`about:blank` 这个 case 值得单独记：它是一个真实存在的 page target，`url` 字段非空，如果拿「url 非空」当判据就会误判为加载成功——和「进程存活就算好」是同一类错误。这条判据是上一轮踩过之后补上的。

---

## 7. WebView2：正常沙箱仍是阻塞项

完整诊断见 `docs/webview2-diagnostics.md`。摘要：

| 配置 | 渲染进程 | 页面加载 |
|---|---|---|
| A. 正常沙箱（无开关） | 0 | ❌ |
| B. `--disable-gpu-sandbox` | 0 | ❌ |
| C. `--in-process-gpu` | 0 | ❌ |
| D. `--no-sandbox` | 1 | ✅ 8200 ms |
| E. `--no-sandbox --disable-gpu` | 1 | ✅ 820 ms |

- **进程存活 ≠ 页面加载。** 上一轮的 14/14 采样判据是 `msedgewebview2.exe` 数量，A/B/C 都「存活」，但都是白屏。
- **要放开的是渲染器沙箱，不是 GPU。** 只豁免 GPU 沙箱无效，GPU 内联也无效。
- **与 GPU 后端无关。** `--disable-gpu` / `d3d11` / `swiftshader` / `--disable-gpu-watchdog` 四种叠加均正常。
- 正常沙箱留下 1 份 crashpad 转储，内含 `FATAL:...gpu_data_manager_impl_private.cc:404] GPU process isn't usable. Goodbye.`

`lib.rs` 现状：

```rust
const BASE_FLAGS: &str   = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";
const FALLBACK_FLAGS: &str = "--no-sandbox";
```

- 默认（双击、无参数）= 纯正常沙箱，`--no-sandbox` 不出现。
- `--gpu-fallback` 或 `USAGI_GPU_FALLBACK=1` 手动打开兜底。
- `--debug-port=<n>` 自动带上兜底（自动化专用）。
- `BASE_FLAGS` 里的 `--disable-features` **不是诊断参数**：只关三处 Edge 独有 UI 覆盖层，不改隔离级别，留在默认配置。

**结论按要求保留：正常沙箱模式仍未启动成功，不得标记为已彻底修复。** 未排查到的方向：Windows AppContainer / 受限令牌策略、WebView2 158.x 在本 build 上的已知回归。需要一台同版本机器做对照。

---

## 8. 测试总账

### 8.1 诊断环境（`--debug-port=`，自动 `--no-sandbox`）

| 套件 | 结果 | 产物 |
|---|---|---|
| Rust 单元（`--lib`） | 167/167 | — |
| 持久化专项 | 14/14（要求 10/10 + 支撑 3/3） | `persistence-regression.json` |
| 白名单识别 | 4/4 | — |
| 原生 IPC 验收 | 35/35 | `native-ipc-e2e.json` |
| UI 精修 + 联动 | 7/7，8 张截图 | `ui-polish.json` + `ui-0*.png` |
| 学习面板 | 49/49 | — |
| 交互 | 18/18 | — |
| 动画 | 24/24 | `artifacts/animation/` |
| 角色 | 31/31 | `artifacts/` |
| UI 冒烟 | ✅ | — |
| 资产检查 | ✅ 23 骨骼 / 7 纹理 / 22 draw call | `artifacts/final-asset/` |

### 8.2 正常沙箱环境（无参数）

| 能力 | 结果 |
|---|---|
| 页面渲染 | ❌ 白屏（无渲染进程） |
| 35 项原生 IPC | ❌ 无法执行（页面不加载） |
| 8 张 UI 截图 | ❌ |
| Rust 185 项 | ✅（不经 WebView2，与上一栏一致） |
| 进程存活 / 端口监听 | ✅（这项会骗人，别当判据） |

---

## 9. 产物清单

```
docs/context-awareness-day4-1.md           本文件
docs/webview2-diagnostics.md               WebView2 专项（含 SessionFlags 异常）
tests/artifacts/v04-1/native-ipc-e2e.json  35 项 + 两套环境
tests/artifacts/v04-1/persistence-regression.json   14 项 + 10/3 映射
tests/artifacts/v04-1/webview2-diagnostics.json     5 组配置原始数据
tests/artifacts/v04-1/ui-polish.json       联动 7 项 + 布局度量
tests/artifacts/v04-1/ui-01..08.png        8 张实际运行截图
tests/artifacts/v04-1/native-ipc-*.png     原生窗口内的提醒态与运行态
src-tauri/tests/persistence_regression.rs  14 项专项测试
src-tauri/tests/persistence-report.mjs     报告生成器
```

---

## 10. 停在这里

按审阅要求停在此处等待人工验收。未做：角色造型修改、ASR / LLM / TTS 接入、Day 5 任何内容。

下一轮如果继续，优先级建议：

1. 找一台同版本 WebView2 的机器跑 `webview2-diagnostics.mjs`，把「本机特有」和「版本回归」分开。
2. 确认「跳过休息后立即开新轮」是否符合预期；若不符合，这是一处独立的产品规则改动。
3. `--no-sandbox` 兜底目前按 `--debug-port` 触发。若要给最终用户用，需要一条不依赖参数的自动降级路径（启动后 N 秒内没收到首帧就带兜底重启）。
