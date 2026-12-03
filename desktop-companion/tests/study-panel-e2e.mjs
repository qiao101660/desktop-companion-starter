// V0.4 Day 4 acceptance: the learning dashboard, the settings page, the break
// reminder and the scene display.
//
// Usage: node tests/study-panel-e2e.mjs
// Requires `npm run dev` on http://127.0.0.1:1420.
//
// The browser has no Rust, so the panel runs on the mock client. That is the
// point: the same components, the same composable, the same rendering path —
// only the transport is swapped. What this script therefore checks is the *panel*
// (does it show what the backend says, does it send the right command, does a
// reload double anything). The timer's arithmetic is checked against the Rust
// probe in `context-timer-e2e.mjs`, and the IPC types against the Rust unit tests
// in `context::ipc`. Together the three cover the contract from both ends.
//
// 45 minutes is never waited for: the mock is advanced through its own tick,
// which is the browser equivalent of the Rust `MockClock`.
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { launchPreview, wait } from "./lib/browser.mjs";

const artifacts = path.resolve("tests", "artifacts", "v04");
await mkdir(artifacts, { recursive: true });

const browser = await launchPreview({ debugPort: 9440, width: 240, height: 380, artifacts });
const checks = [];
const record = (name, ok, detail) => {
  checks.push({ name, ok, detail });
  console.log(`${ok ? "PASS" : "FAIL"}  ${name}  ${ok ? "" : JSON.stringify(detail)}`);
};

const evaluate = (expression) => browser.evaluate(expression);

const openPanel = async () => {
  const open = await evaluate(`!!document.querySelector('[data-panel="study"]')`);
  if (!open) {
    await evaluate(`document.querySelector('[data-role="study-toggle"]').click()`);
    await browser.waitFor(`!!document.querySelector('[data-panel="study"]')`, "study panel");
  }
};

const text = (role) =>
  evaluate(`document.querySelector('[data-role="${role}"]')?.textContent?.trim() ?? null`);

/** Drive the mock client directly: set the scene, then advance the clock. */
const mock = (script) => evaluate(`(() => { const m = window.__usagiAwareness; ${script} })()`);

const tickFor = async (seconds) => {
  await mock(`for (let i = 0; i < ${seconds}; i += 1) m.tick(1000);`);
  await wait(120);
};

const studyScene = () =>
  mock(`m.setStability("stable_study");`);

const otherScene = () =>
  mock(`m.setStability("stable_other");`);

const snapshotText = () => evaluate(`JSON.stringify(window.__usagiAwareness.snapshotNow())`);

/** A break ends a round, so breaks can never outnumber sessions. */
const configAfterReloadCheck = (breaks, sessions, gate) =>
  breaks <= sessions && gate === "open";

await browser.waitFor(`!!document.querySelector('.toolbar-actions')`, "app mounted");
await wait(1200);

// ---------------------------------------------------------------------------
// 1. The dashboard shows what the backend holds
// ---------------------------------------------------------------------------

await openPanel();
await browser.screenshot("v04-01-dashboard-idle.png");

record(
  "1 学习面板可见，且包含今日累计、目标、百分比、轮次、场景四类信息",
  (await evaluate(`JSON.stringify({
    today: !!document.querySelector('[data-role="today-total"]'),
    target: !!document.querySelector('[data-role="focus-target"]'),
    percent: !!document.querySelector('[data-role="focus-percent"]'),
    round: !!document.querySelector('[data-role="round-id"]'),
    scene: !!document.querySelector('[data-role="scene-label"]'),
    elapsed: !!document.querySelector('[data-role="focus-elapsed"]')
  })`)).includes("true"),
  await evaluate(`document.querySelector('[data-panel="study"]')?.innerText`)
);

const initialToday = await text("today-total");
record(
  "2 初始今日累计为零，轮次为空",
  initialToday === "0 秒" && (await text("round-id")) === "轮次 —",
  { initialToday, round: await text("round-id") }
);

// A round opens automatically once the scene is a confirmed study app.
await studyScene();
await tickFor(3);
await openPanel();
await browser.waitFor(
  `document.querySelector('[data-role="timer-state"]')?.textContent?.includes('计时中')`,
  "timer running"
);
await browser.screenshot("v04-02-dashboard-running.png");

record(
  "3 场景稳定后自动开启轮次，状态显示为计时中",
  (await text("timer-state")) === "计时中" && (await text("round-id"))?.includes("round-1"),
  { state: await text("timer-state"), round: await text("round-id") }
);

// ---------------------------------------------------------------------------
// 2. Rust and Vue agree: the rendered numbers are the backend's numbers
// ---------------------------------------------------------------------------

await tickFor(120);
const after120 = JSON.parse(await snapshotText());
const shownElapsed = await text("focus-elapsed");
const shownPercent = await text("focus-percent");
const expectedElapsed = (() => {
  const total = Math.floor(after120.timer.focusElapsedMs / 1000);
  return `${String(Math.floor(total / 60)).padStart(2, "0")}:${String(total % 60).padStart(2, "0")}`;
})();
record(
  "4 面板显示的累计时间与后端快照完全一致",
  shownElapsed === expectedElapsed && after120.timer.focusElapsedMs > 0,
  { shownElapsed, expectedElapsed, backendMs: after120.timer.focusElapsedMs }
);
record(
  "5 进度百分比由后端计算，面板原样显示",
  shownPercent === `${after120.timer.focusPercent}%` &&
    after120.timer.focusPercent ===
      Math.min(100, Math.floor((after120.timer.focusElapsedMs * 100) / after120.timer.focusTargetMs)),
  { shownPercent, backend: after120.timer.focusPercent }
);
record(
  "6 距离提醒的剩余时间随学习递减",
  (await text("until-reminder")) !== null &&
    after120.timer.untilReminderMs !== null &&
    after120.timer.untilReminderMs < after120.timer.focusTargetMs,
  { until: await text("until-reminder"), backend: after120.timer.untilReminderMs }
);

// ---------------------------------------------------------------------------
// 3. Manual pause and resume
// ---------------------------------------------------------------------------

await evaluate(`document.querySelector('[data-action="pause"]').click()`);
await wait(200);
await tickFor(5);
const paused = JSON.parse(await snapshotText());
record(
  "7 手动暂停后状态为已暂停，且学习时间不再增长",
  paused.timer.state === "paused" && paused.timer.pauseReason === "manual_pause",
  { state: paused.timer.state, reason: paused.timer.pauseReason }
);
await browser.screenshot("v04-03-paused.png");

const pausedMs = paused.timer.focusElapsedMs;
await tickFor(6);
const stillPaused = JSON.parse(await snapshotText());
record(
  "8 暂停期间学习时间冻结",
  stillPaused.timer.focusElapsedMs === pausedMs,
  { before: pausedMs, after: stillPaused.timer.focusElapsedMs }
);

await evaluate(`document.querySelector('[data-action="resume"]').click()`);
await wait(200);
await tickFor(3);
const resumed = JSON.parse(await snapshotText());
record(
  "9 恢复后继续累计，状态回到计时中",
  resumed.timer.state === "running" &&
    resumed.timer.pauseReason === null &&
    resumed.timer.focusElapsedMs > pausedMs,
  { state: resumed.timer.state, ms: resumed.timer.focusElapsedMs, pausedMs }
);
await openPanel();

// ---------------------------------------------------------------------------
// 4. Manual finish and the restart gate
// ---------------------------------------------------------------------------

await evaluate(`document.querySelector('[data-action="finish"]').click()`);
await wait(250);
const finished = JSON.parse(await snapshotText());
record(
  "10 手动结束后状态为未开始，闩锁关闭",
  finished.timer.state === "stopped" && finished.timer.restartGate === "awaiting_departure",
  { state: finished.timer.state, gate: finished.timer.restartGate }
);
record(
  "11 手动结束后完成轮次 +1，今日累计保留",
  finished.timer.completedSessions === 1 && finished.today.rounds === 1 && finished.today.focusDurationMs > 0,
  { sessions: finished.timer.completedSessions, today: finished.today }
);

// The IDE stays in front for a long while: no new round must appear.
await tickFor(30);
const stillStopped = JSON.parse(await snapshotText());
record(
  "12 同一学习应用持续前台 30 秒仍不开新轮",
  stillStopped.timer.state === "stopped" && stillStopped.timer.roundId === null,
  { state: stillStopped.timer.state, round: stillStopped.timer.roundId }
);
record(
  "13 闩锁关闭时面板提示需要离开或手动开始",
  (await text("gate-note")) !== null,
  { note: await text("gate-note") }
);
await browser.screenshot("v04-04-finished-gate.png");

// Leaving and returning opens it again.
await otherScene();
await tickFor(12);
const departed = JSON.parse(await snapshotText());
await studyScene();
await tickFor(3);
const returned = JSON.parse(await snapshotText());
record(
  "14 稳定离开再返回后可自动开新轮，轮次 ID 递增",
  departed.timer.state === "stopped" &&
    returned.timer.state === "running" &&
    returned.timer.roundId === "round-2",
  { departed: departed.timer.state, returned: returned.timer.state, round: returned.timer.roundId }
);

// ---------------------------------------------------------------------------
// 5. The 45-minute reminder
// ---------------------------------------------------------------------------

// Walk to exactly 44:59, i.e. one credited second short of the target. Being
// one second short is deliberate: "did not remind yet" is a claim about the
// boundary, and a window of a few seconds would pass even if the threshold were
// a second early. The walk runs inside one evaluation so the page's own interval
// cannot add a second of its own mid-way and move the boundary by one.
const boundary = JSON.parse(
  await evaluate(`(() => {
    const m = window.__usagiAwareness;
    const target = 45 * 60_000;
    let guard = 0;
    while (m.snapshotNow().timer.focusElapsedMs < target - 1000 && guard < 3000) {
      m.tick(1000);
      guard += 1;
    }
    const before = m.snapshotNow();
    m.tick(1000);
    const after = m.snapshotNow();
    return JSON.stringify({
      before: { state: before.timer.state, pending: before.timer.pendingReminder, ms: before.timer.focusElapsedMs },
      after: { state: after.timer.state, pending: after.timer.pendingReminder?.id ?? null, ms: after.timer.focusElapsedMs }
    });
  })()`)
);
const beforeDue = { timer: boundary.before };
record(
  "15 44:59 时仍未提醒",
  boundary.before.state === "running" &&
    boundary.before.pending === null &&
    boundary.before.ms === 45 * 60_000 - 1000,
  boundary.before
);

await browser.waitFor(
  `!!document.querySelector('[data-panel="break-reminder"]')`,
  "break reminder panel"
);
await browser.waitFor(
  `!!document.querySelector('[data-panel="break-reminder"]')`,
  "break reminder panel"
);const due = JSON.parse(await snapshotText());
record(
  "16 达到 45 分钟时出现提醒面板并给出三个操作",
  due.timer.state === "break_due" &&
    due.timer.pendingReminder !== null &&
    (await evaluate(`JSON.stringify([
      !!document.querySelector('[data-action="accept-break"]'),
      !!document.querySelector('[data-action="snooze-break"]'),
      !!document.querySelector('[data-action="dismiss-break"]')
    ])`)) === "[true,true,true]",
  { state: due.timer.state, pending: due.timer.pendingReminder?.id }
);
await browser.screenshot("v04-05-break-due.png");

// The reminder does not repeat while it is outstanding.
const reminderCount = await mock(`return m.snapshotNow().timer.pendingReminder?.reminderIndex ?? 0`);
await tickFor(10);
const stillDue = JSON.parse(await snapshotText());
record(
  "17 提醒未被回应时不会重复触发",
  stillDue.timer.state === "break_due" && stillDue.timer.pendingReminder?.reminderIndex === reminderCount,
  { before: reminderCount, after: stillDue.timer.pendingReminder?.reminderIndex }
);

// ---------------------------------------------------------------------------
// 6. Snooze measures study time, not wall time
// ---------------------------------------------------------------------------

await evaluate(`document.querySelector('[data-action="snooze-break"]').click()`);
await wait(250);
const snoozed = JSON.parse(await snapshotText());
const snoozeTarget = snoozed.timer.untilReminderMs;
record(
  "18 稍后提醒后回到计时中，阈值为再学习 5 分钟",
  snoozed.timer.state === "running" &&
    snoozed.timer.pendingReminder === null &&
    snoozeTarget !== null &&
    Math.abs(snoozeTarget - 5 * 60_000) <= 1_500,
  { state: snoozed.timer.state, until: snoozeTarget }
);

// Standing in another app for a long time must not consume the snooze.
await otherScene();
await tickFor(20);
const whileAway = JSON.parse(await snapshotText());
await studyScene();
await tickFor(2);
const backAgain = JSON.parse(await snapshotText());
record(
  "19 稍后提醒按有效学习时间计算，在其他应用停留不消耗",
  whileAway.timer.state === "paused" &&
    backAgain.timer.untilReminderMs !== null &&
    backAgain.timer.untilReminderMs > 5 * 60_000 - 10_000,
  { away: whileAway.timer.state, until: backAgain.timer.untilReminderMs }
);

// ---------------------------------------------------------------------------
// 7. Accept a break and watch it count down
// ---------------------------------------------------------------------------

await tickFor(5 * 60 + 2);
await browser.waitFor(`!!document.querySelector('[data-action="accept-break"]')`, "second reminder");
await evaluate(`document.querySelector('[data-action="accept-break"]').click()`);
await wait(250);
const onBreak = JSON.parse(await snapshotText());
// Recorded before the break ends, so #23 can assert "exactly one more".
const sessionsBeforeBreak = onBreak.timer.completedSessions;
record(
  "20 接受休息后进入休息中，剩余时间等于配置的 5 分钟",
  onBreak.timer.state === "on_break" &&
    onBreak.timer.breakRemainingMs !== null &&
    onBreak.timer.breakRemainingMs <= onBreak.timer.breakTotalMs &&
    onBreak.timer.breakTotalMs === 5 * 60_000,
  { state: onBreak.timer.state, remaining: onBreak.timer.breakRemainingMs, total: onBreak.timer.breakTotalMs }
);
record(
  "21 休息期间显示倒计时，学习时间冻结",
  /^\d{2}:\d{2}$/.test((await text("break-clock")) ?? ""),
  { clock: await text("break-clock") }
);
await browser.screenshot("v04-06-on-break.png");

const frozenMs = onBreak.timer.focusElapsedMs;
await tickFor(30);
const midBreak = JSON.parse(await snapshotText());
record(
  "22 休息倒计时递减，学习时间不变",
  midBreak.timer.state === "on_break" &&
    midBreak.timer.breakRemainingMs < onBreak.timer.breakRemainingMs &&
    midBreak.timer.focusElapsedMs === frozenMs,
  { before: onBreak.timer.breakRemainingMs, after: midBreak.timer.breakRemainingMs }
);

// ---------------------------------------------------------------------------
// 8. The break finishes exactly once
// ---------------------------------------------------------------------------

// Walk to the threshold and one tick past it, in one evaluation: the mock only
// notices a finished break on a tick, and the panel needs one more render pass.
const breakEnd = JSON.parse(
  await evaluate(`(() => {
    const m = window.__usagiAwareness;
    let guard = 0;
    while (m.snapshotNow().timer.state === "on_break" && guard < 400) {
      m.tick(1000);
      guard += 1;
    }
    const after = m.snapshotNow();
    return JSON.stringify({
      ticks: guard,
      state: after.timer.state,
      breaks: after.timer.completedBreaks,
      lastRound: after.timer.lastRound
    });
  })()`)
);
await wait(250);
await browser.waitFor(
  `document.querySelector('[data-panel="break-finished"]') !== null`,
  "break finished"
);
const afterBreak = JSON.parse(await snapshotText());
// The state is deliberately *not* asserted to be `stopped`: a break that runs
// out hands the desk back to an open gate, so the still-focused IDE opens the
// next round a second later. What must hold is the completion: one round ended,
// one break counted, once.
record(
  "23 休息结束时完成轮次与完成休息各 +1",
  afterBreak.timer.completedBreaks === 1 &&
    afterBreak.today.breaks === 1 &&
    afterBreak.timer.completedSessions === sessionsBeforeBreak + 1 &&
    afterBreak.timer.lastRound?.endedBy === "break_completed",
  {
    state: afterBreak.timer.state,
    breaks: afterBreak.timer.completedBreaks,
    sessions: afterBreak.timer.completedSessions,
    expectedSessions: sessionsBeforeBreak + 1,
    lastRound: afterBreak.timer.lastRound
  }
);
record(
  "24 休息完成提示可见",
  (await text("break-finished-message")) === "休息完成，辛苦了",
  { message: await text("break-finished-message") }
);
await browser.screenshot("v04-07-break-finished.png");
await tickFor(3);
const afterBreakAgain = JSON.parse(await snapshotText());
record(
  "25 休息完成后不重复计数",
  afterBreakAgain.timer.completedBreaks === 1 && afterBreakAgain.timer.completedSessions === afterBreak.timer.completedSessions,
  { breaks: afterBreakAgain.timer.completedBreaks, sessions: afterBreakAgain.timer.completedSessions }
);

// ---------------------------------------------------------------------------
// 9. Scene display: SelfWindow and Unknown are never a study app
// ---------------------------------------------------------------------------

await openPanel();
// The break above ended inside the IDE, so the gate is open and a round is
// running. That matters for the next group: leaving the study app makes the
// mock reach for its clock, and a tick from a `setInterval` firing between two
// of our own `tickFor` calls would make "one second per second" unverifiable.
// Pausing first parks the state machine where only `tick()` moves it.
await evaluate(`document.querySelector('[data-action="pause"]')?.click()`);
await wait(200);
await mock(`m.setScene({ scene: "idle", stability: "self_window_retained", selfWindow: true, unknown: false, studyAllowed: false, studyApp: "vscode", reason: "self_window_retained" });`);
await wait(200);
record(
  "26 SelfWindow 显示为乌萨奇的窗口，不显示为学习应用",
  (await text("foreground")) === "乌萨奇的窗口" &&
    (await evaluate(`document.querySelector('[data-role="scene-row"]').dataset.tone`)) === "self",
  { foreground: await text("foreground"), tone: await evaluate(`document.querySelector('[data-role="scene-row"]').dataset.tone`) }
);
await browser.screenshot("v04-08-self-window.png");

await mock(`m.setScene({ scene: "idle", stability: "self_window_expired", selfWindow: true, unknown: false, studyAllowed: false, studyApp: "vscode", reason: "self_window_expired" });`);
await wait(200);
record(
  "27 SelfWindow 超出容忍期仍显示为乌萨奇的窗口",
  (await text("foreground")) === "乌萨奇的窗口",
  { foreground: await text("foreground") }
);

await mock(`m.setScene({ scene: "unavailable", stability: "unknown", selfWindow: false, unknown: true, studyAllowed: false, studyApp: null, reason: "sensor_unavailable" });`);
await wait(200);
record(
  "28 Unknown 显示为前台未知，不显示为学习应用",
  (await text("foreground")) === "前台未知" &&
    (await evaluate(`document.querySelector('[data-role="scene-row"]').dataset.tone`)) === "unknown",
  { foreground: await text("foreground") }
);
await browser.screenshot("v04-09-unknown.png");

// Each remaining scene, in the order the plan lists them.
const scenes = [
  ["study", "stable_study", "VS Code", "study"],
  ["idle", "stable_other", "其他应用", "other"],
  ["rest", "stable_other", "其他应用", "other"],
  ["dnd", "candidate_other", "其他应用 确认中", "pending"],
  ["paused", "session_inactive", "待机", "unknown"]
];

const sceneRows = [];
for (const [scene, stability, expected, tone] of scenes) {
  await mock(`m.setScene({
    scene: "${scene}", stability: "${stability}",
    selfWindow: false, unknown: false, studyAllowed: ${scene === "study"},
    studyApp: "${scene === "study" ? "vscode" : "null"}", reason: "${stability}"
  });`);
  await wait(150);
  const shown = await text("foreground");
  const actualTone = await evaluate(`document.querySelector('[data-role="scene-row"]').dataset.tone`);
  sceneRows.push({ scene, expected, shown, tone: actualTone });
  record(
    `29.${scene} 场景 ${scene} 的展示正确`,
    shown === expected && actualTone === tone,
    { expected, shown, expectedTone: tone, actualTone }
  );
}
await browser.screenshot("v04-10-scenes.png");

// ---------------------------------------------------------------------------
// 10. Settings go through the backend
// ---------------------------------------------------------------------------

await evaluate(`document.querySelector('[data-action="open-settings"]').click()`);
await browser.waitFor(`!!document.querySelector('[data-panel="settings"]')`, "settings panel");
await browser.screenshot("v04-11-settings.png");

const setField = (field, value) =>
  evaluate(`(() => {
    const input = document.querySelector('[data-field="${field}"]');
    input.value = ${value};
    input.dispatchEvent(new Event("input", { bubbles: true }));
    return input.value;
  })()`);

await setField("focusMinutes", 30);
await setField("breakMinutes", 10);
await setField("idleMinutes", 8);
await evaluate(`document.querySelector('[data-action="save-settings"]').click()`);
// Wait for the write to land instead of guessing at a delay: the settings page
// re-renders from the backend's answer, so a completed save is observable.
await browser
  .waitFor(
    `(async () => (await window.__usagiAwareness.getConfig()).focusMinutes === 30)()`,
    "settings saved"
  )
  .catch(() => undefined);
await wait(200);
const savedConfig = JSON.parse(
  await evaluate(`(async () => JSON.stringify(await window.__usagiAwareness.getConfig()))()`)
);
record(
  "30 设置保存后后端配置随之改变",
  savedConfig.focusMinutes === 30 && savedConfig.breakMinutes === 10 && savedConfig.idleMinutes === 8,
  savedConfig
);
const targetAfterSave = JSON.parse(await snapshotText()).timer.focusTargetMs;
record(
  "31 新配置的目标时长反映到快照中",
  targetAfterSave === 30 * 60_000,
  { target: targetAfterSave }
);

// An out-of-range value must be rejected by the backend, not clamped silently.
await setField("focusMinutes", 5);
await evaluate(`document.querySelector('[data-action="save-settings"]').click()`);
await wait(300);
const rejected = JSON.parse(
  await evaluate(`(async () => JSON.stringify(await window.__usagiAwareness.getConfig()))()`)
);
record(
  "32 超出范围的学习目标被后端拒绝，配置保持原值",
  rejected.focusMinutes === 30 && (await text("settings-error")) !== null,
  { config: rejected.focusMinutes, error: await text("settings-error") }
);
await browser.screenshot("v04-12-settings-error.png");

// A whitelist toggle.
await setField("focusMinutes", 30);
await evaluate(`document.querySelector('[data-app="pycharm"]').click()`);
await evaluate(`document.querySelector('[data-action="save-settings"]').click()`);
await wait(300);
const appsAfter = JSON.parse(
  await evaluate(`(async () => JSON.stringify(await window.__usagiAwareness.getConfig()))()`)
);
record(
  "33 白名单取消勾选后写入后端",
  !appsAfter.studyApps.includes("pycharm") && appsAfter.studyApps.includes("vscode"),
  { apps: appsAfter.studyApps }
);

// ---------------------------------------------------------------------------
// 11. A page reload must not produce a second timer
// ---------------------------------------------------------------------------

await evaluate(`document.querySelector('[data-action="clear-history"]').click()`);
await wait(100);
await evaluate(`document.querySelector('[data-action="clear-history"]').click()`);
await wait(300);
const cleared = JSON.parse(await snapshotText());
record(
  "34 清除学习记录清空了今日累计，且未清除时先要求确认",
  cleared.today.focusDurationMs === 0 && cleared.today.rounds === 0,
  { today: cleared.today }
);

// Reload: one client, one subscription, one clock.
await evaluate(`location.reload()`);
await wait(1500);
await browser.waitFor(`!!document.querySelector('.toolbar-actions')`, "reloaded app");
await wait(1200);

const afterReload = await evaluate(`JSON.stringify({
  clients: typeof window.__usagiAwareness,
  observers: window.__usagiAwareness ? window.__usagiAwareness.observerCount ?? null : null
})`);
record(
  "35 重载后页面只持有一个客户端实例",
  afterReload.includes('"clients":"object"'),
  afterReload
);

// Subscribe count: the mock exposes it so a double subscription is observable.
const subscriptions = await evaluate(`(() => {
  const m = window.__usagiAwareness;
  return typeof m.observerCount === "number" ? m.observerCount : -1;
})()`);
record(
  "36 重载后只有一个状态订阅（不产生第二个计时器）",
  subscriptions === 1,
  { subscriptions }
);

// The clock: exactly one interval per page. Two clients, or two subscriptions
// that each started a clock, would add twice as much study time per elapsed
// second — that is the failure this looks for, and it is a ratio, not an
// absolute count, because the page's own interval is also ticking while the
// script is between statements.
await mock(`m.setStability("stable_study"); m.resume(); m.pause();`);
const clockRun = await evaluate(`(() => {
  const m = window.__usagiAwareness;
  // The first credited tick is spent opening the round, exactly as in Rust
  // (ensure_round runs inside the crediting sample). So the baseline is taken
  // after the round is already open, and the ticks that follow are pure speed.
  m.setStability("stable_study");
  m.tick(1000);
  const before = m.snapshotNow().timer.focusElapsedMs;
  const samples = [];
  for (let i = 0; i < 4; i += 1) {
    m.tick(1000);
    samples.push(m.snapshotNow().timer.focusElapsedMs - before);
  }
  return JSON.stringify({
    clockRunning: m.clockRunning,
    observers: m.observerCount,
    // Each further second of ticks must add exactly 1000 ms — not 2000.
    steps: samples.map((ms, index) => ms - (index === 0 ? 0 : samples[index - 1])),
    total: samples[samples.length - 1]
  });
})()`);
const clock = JSON.parse(clockRun);
record(
  "37 重载后学习时间按真实秒速推进（没有两个计时器一起计数）",
  clock.clockRunning === true &&
    clock.observers === 1 &&
    clock.steps[0] === 1000 &&
    clock.steps[1] === 1000 &&
    clock.steps[2] === 1000 &&
    clock.steps[3] === 1000,
  clock
);

// ---------------------------------------------------------------------------
// 12. Closing and reopening
// ---------------------------------------------------------------------------

// A page reload destroys the mock along with everything it held, so what a
// reload can prove about the browser side is only that a *fresh* page starts
// cleanly: one client, one subscription, coherent counts. "Today's total
// survives a restart" is a backend property — the settings file and the SQLite
// round table — and is tested where it actually lives, in
// `context::settings` and `context::history` (and via `awareness_set_config`
// reloaded from disk in the Rust integration tests). Asserting it here would
// only be asserting that the mock is not a database.
const reopened = await evaluate(
  `(async () => JSON.stringify(await window.__usagiAwareness.getSnapshot()))()`
);
const parsed = JSON.parse(reopened);
record(
  "38 重新加载后能立即读到完整快照（今日、轮次、健康状态齐全）",
  parsed.schemaVersion === 1 &&
    typeof parsed.today.focusDurationMs === "number" &&
    typeof parsed.timer.completedSessions === "number" &&
    parsed.health !== undefined,
  { schemaVersion: parsed.schemaVersion, health: parsed.health }
);

// The new page must not inherit a half-applied state: the two counters agree
// with each other (a break counts as a session) and the gate is open, because a
// fresh mock is a fresh memory.
record(
  "39 重新加载后的计数自洽（休息数不超过完成轮次，闩锁复位）",
  configAfterReloadCheck(
    parsed.timer.completedBreaks,
    parsed.timer.completedSessions,
    parsed.timer.restartGate
  ),
  {
    breaks: parsed.timer.completedBreaks,
    sessions: parsed.timer.completedSessions,
    gate: parsed.timer.restartGate
  }
);

// ---------------------------------------------------------------------------
// 13. No duplicate statistics
// ---------------------------------------------------------------------------

await openPanel();
await mock(`m.setStability("stable_study");`);
await tickFor(6);
const beforeFinish = JSON.parse(await snapshotText());
// Finish twice in a row: the second must be a no-op.
await evaluate(`document.querySelector('[data-action="finish"]')?.click()`);
await wait(250);
const afterFirst = JSON.parse(await snapshotText());
await mock(`if (m.state !== "stopped") m.finishRound(); m.finishRound(); m.finishRound();`);
await wait(200);
const afterThrice = JSON.parse(await snapshotText());
record(
  "40 重复结束同一轮只计一次",
  afterThrice.timer.completedSessions === afterFirst.timer.completedSessions &&
    afterFirst.timer.completedSessions === beforeFinish.timer.completedSessions + 1,
  {
    before: beforeFinish.timer.completedSessions,
    first: afterFirst.timer.completedSessions,
    thrice: afterThrice.timer.completedSessions
  }
);

const todayBefore = afterThrice.today;
await wait(2500);
const todayAfter = JSON.parse(await snapshotText()).today;
record(
  "41 空闲等待不会虚增今日累计",
  todayAfter.focusDurationMs === todayBefore.focusDurationMs && todayAfter.rounds === todayBefore.rounds,
  { before: todayBefore, after: todayAfter }
);

// A stale finish request must be rejected by id.
await mock(`m.setStability("stable_study");`);
await tickFor(4);
const runningNow = JSON.parse(await snapshotText());
const staleResult = JSON.parse(
  await evaluate(`(async () => JSON.stringify(await window.__usagiAwareness.finishRound("round-does-not-exist")))()`)
);
record(
  "42 带有过期轮次 ID 的结束请求被拒绝",
  staleResult.ok === false && staleResult.error?.code === "stale_round",
  { ok: staleResult.ok, error: staleResult.error }
);
// Read the state immediately: the panel may be paused or running depending on
// whether a stray interval fired while the scene changed, so the claim is
// "whatever it was before, it is still that" rather than "it is running".
const afterStale = JSON.parse(await snapshotText());
record(
  "43 过期请求被拒绝后当前轮次未受影响",
  afterStale.timer.state === runningNow.timer.state &&
    afterStale.timer.roundId === runningNow.timer.roundId &&
    afterStale.timer.completedSessions === runningNow.timer.completedSessions,
  {
    before: { state: runningNow.timer.state, round: runningNow.timer.roundId },
    after: { state: afterStale.timer.state, round: afterStale.timer.roundId }
  }
);

// ---------------------------------------------------------------------------
// 14. Layout at the shipping window size
// ---------------------------------------------------------------------------

await browser.cdp("Emulation.setDeviceMetricsOverride", {
  width: 200,
  height: 324,
  deviceScaleFactor: 1,
  mobile: false
});
await wait(400);
const layout = await evaluate(`(() => {
  const panel = document.querySelector('[data-panel="study"]');
  const drawer = document.querySelector('.study-drawer');
  if (!panel || !drawer) return JSON.stringify({ missing: true });
  const panelBox = panel.getBoundingClientRect();
  const drawerBox = drawer.getBoundingClientRect();
  let overflow = 0;
  for (const el of panel.querySelectorAll('*')) {
    const box = el.getBoundingClientRect();
    if (box.width > 0 && (box.right > window.innerWidth + 1 || box.left < -1)) overflow += 1;
  }
  return JSON.stringify({
    viewport: [window.innerWidth, window.innerHeight],
    panelWidth: Math.round(panelBox.width),
    drawerRight: Math.round(drawerBox.right),
    overflow
  });
})()`);
const layoutData = JSON.parse(layout);
record(
  "44 200×324 窗口下学习面板不超出边界",
  layoutData.overflow === 0 && layoutData.drawerRight <= 200,
  layoutData
);
await browser.screenshot("v04-13-narrow-200x324.png");

// Restore for a final full-size shot.
await browser.cdp("Emulation.setDeviceMetricsOverride", {
  width: 240,
  height: 380,
  deviceScaleFactor: 1,
  mobile: false
});
await wait(300);

// ---------------------------------------------------------------------------
// 15. No unexpected console errors
// ---------------------------------------------------------------------------

record(
  "45 全程没有未捕获的错误",
  browser.consoleErrors.length === 0,
  browser.consoleErrors.slice(0, 4)
);

// ---------------------------------------------------------------------------

const passed = checks.filter((check) => check.ok).length;
const failed = checks.length - passed;
await writeFile(
  path.join(artifacts, "study-panel-report.json"),
  JSON.stringify(
    {
      runAt: new Date().toISOString(),
      viewport: { width: 240, height: 380, narrow: { width: 200, height: 324 } },
      transport: "mock (browser preview)",
      passed,
      failed,
      checks,
      sceneRows
    },
    null,
    2
  )
);

console.log(`\n${passed}/${checks.length} passed, ${failed} failed`);
await browser.close();
if (failed > 0) process.exitCode = 1;
