/**
 * Study timer acceptance (V0.4 Day 3).
 *
 * Every boundary here is measured in tens of minutes, so none of them can be
 * exercised by waiting. Each scenario is replayed by the probe through the
 * *real* classifier and the *real* study tracker on a mock clock, and the
 * numbers checked below are the tracker's own output, not a reimplementation.
 *
 * The nine boundaries the acceptance calls out, and where each one is asserted:
 *
 * 1. 44:58 -> 45:00 boundary .................. "1" here, unit test in tracker.rs
 * 2. one reminder at 45:00 .................... "2"
 * 3. study keeps accruing in break_due ........ "3"
 * 4. snooze waits for 5 min of *study* ........ "4"
 * 5. no credit while switching ................ "5"
 * 6. no credit during our own window .......... "6"
 * 7. no credit while the foreground is unknown  "7"
 * 8. idle for 300 s pauses the round .......... "8"
 * 9. a gap over 6 s is not back-filled ........ "9"
 *
 * Run: node tests/context-timer-e2e.mjs
 */
import { execFile } from "node:child_process";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);

const HERE = path.dirname(fileURLToPath(import.meta.url));
const TAURI_DIR = path.join(HERE, "..", "src-tauri");
const PROBE = path.join(TAURI_DIR, "target", "debug", "context_probe.exe");

const checks = [];
const passed = [];
const failed = [];
const skipped = [];

function check(name, ok, detail) {
  checks.push({ name, ok: Boolean(ok), detail });
  if (ok) passed.push(name);
  else failed.push(`${name}: ${JSON.stringify(detail)}`);
  console.log(`${ok ? "PASS" : "FAIL"}  ${name}${ok ? "" : `  ${JSON.stringify(detail)}`}`);
}

/**
 * A conclusion the environment did not allow.
 *
 * Kept separate from a failure so "we could not test this" never hides behind
 * "this passed".
 */
function notTested(name, reason) {
  skipped.push(`${name}: ${reason}`);
  console.log(`SKIP  ${name}  ${reason}`);
}

async function build() {
  await execFileAsync("cargo", ["build", "--offline", "--bins"], {
    cwd: TAURI_DIR,
    timeout: 600_000,
  });
  if (!existsSync(PROBE)) throw new Error("probe binary missing after build");
}

function parseLines(stdout) {
  return stdout
    .split(/\r?\n/)
    .map((entry) => entry.trim())
    .filter((entry) => entry.startsWith("{"))
    .map((entry) => JSON.parse(entry));
}

async function run(args, timeout = 120_000) {
  const { stdout } = await execFileAsync(PROBE, args, { timeout });
  return parseLines(stdout);
}

/** A replayed timer timeline: every JSON line the probe printed. */
async function timeline(scenario) {
  return run(["--track-timeline", "--scenario", scenario]);
}

const milestones = (rows) => rows.filter((row) => row.event === "milestone");
const reminders = (rows) => rows.filter((row) => row.event === "reminder");
const states = (rows) => rows.filter((row) => row.event === "state");
const summary = (rows) => rows.find((row) => row.event === "summary");

const milestone = (rows, label) => milestones(rows).find((row) => row.label === label);

async function main() {
  await build();

  // --- 1 & 2. the 44:58 / 45:00 boundary, and exactly one reminder -----
  {
    const rows = await timeline("boundary");
    const at4459 = milestone(rows, "44:59");
    const at4500 = milestone(rows, "45:00");

    check(
      "1 44:59 的有效学习时间为 2 699 000 ms（44 分 59 秒）",
      at4459?.focusMs === 2_699_000,
      at4459?.focusMs
    );
    check(
      "1 44:59 时目标仍是 2 700 000 ms，尚未触发提醒",
      at4459?.focusTargetMs === 2_700_000 && at4459?.reminders === 0,
      { target: at4459?.focusTargetMs, reminders: at4459?.reminders }
    );
    check(
      "1 45:00 时有效学习时间正好等于目标 2 700 000 ms",
      at4500?.focusMs === 2_700_000,
      at4500?.focusMs
    );
    check(
      "2 45:00 只产生一条提醒",
      reminders(rows).length === 1,
      reminders(rows).map((row) => row.id)
    );
    check(
      "2 提醒的 id 由轮次与序号组成，可追溯到 round-1",
      reminders(rows)[0]?.id === "round-1#reminder-1",
      reminders(rows)[0]?.id
    );
    check(
      "2 提醒触发后状态进入 break_due",
      at4500?.state === "break_due",
      at4500?.state
    );
    check(
      "2 提醒抛出后下一阈值被清空，不会在同一阈值重复提醒",
      at4500?.nextReminderAtMs === null,
      at4500?.nextReminderAtMs
    );
  }

  // --- 3. break_due keeps accepting study ------------------------------
  {
    const rows = await timeline("boundary");
    const after = milestone(rows, "47:00 after the reminder");
    check(
      "3 break_due 之后继续学习的 2 分钟仍然累计（2 820 000 ms）",
      after?.focusMs === 2_820_000,
      after?.focusMs
    );
    check(
      "3 继续学习期间没有再产生第二条提醒",
      after?.reminders === 1,
      after?.reminders
    );
    check(
      "3 break_due 不是终态，轮次仍是 round-1",
      after?.round === "round-1" && after?.state === "break_due",
      { round: after?.round, state: after?.state }
    );
  }

  // --- 4. snoozing waits for five minutes of study ----------------------
  {
    const rows = await timeline("snooze");
    const twoMinutes = milestone(rows, "2 min of study");
    const away = milestone(rows, "10 min away");
    const reached = milestone(rows, "50:00 of credit (5 min past the snooze)");

    check(
      "4 稍后提醒把下一阈值设为「当前有效累计 + 5 分钟」",
      twoMinutes?.nextReminderAtMs === 3_000_000,
      twoMinutes?.nextReminderAtMs
    );
    check(
      "4 离开的 10 分钟里累计时间不动，阈值也不动",
      away?.focusMs === 2_820_000 && away?.nextReminderAtMs === 3_000_000,
      { focusMs: away?.focusMs, next: away?.nextReminderAtMs }
    );
    check(
      "4 离开的 10 分钟期间没有补发提醒",
      away?.reminders === 1,
      away?.reminders
    );
    check(
      "4 达到 5 分钟有效学习时再次提醒",
      reminders(rows).length === 2 && reminders(rows)[1]?.index === 2,
      reminders(rows).map((row) => row.id)
    );
    check(
      "4 第二条提醒是同一轮次下的新提醒，不是第一条重复",
      reminders(rows)[1]?.id === "round-1#reminder-2",
      reminders(rows)[1]?.id
    );
    check(
      "4 学生效时间达到 3 000 000 ms 的那一刻才提醒",
      reached?.focusMs === 3_000_000,
      reached?.focusMs
    );
  }

  // --- the break itself -------------------------------------------------
  {
    const rows = await timeline("break");
    const twoMinutes = milestone(rows, "2:00 of break");
    const finished = rows.find((row) => row.event === "break_finished");
    const at500 = milestone(rows, "5:00 of break");

    check(
      "休息 2:00 时剩余 180 000 ms",
      twoMinutes?.breakRemainingMs === 180_000,
      twoMinutes?.breakRemainingMs
    );
    check(
      "休息期间学习时间冻结在提醒时的 2 700 000 ms",
      twoMinutes?.focusMs === 2_700_000,
      twoMinutes?.focusMs
    );
    check(
      "休息不要求键鼠输入：全程没有学习应用前台也照常计时",
      finished?.breakMs === 300_000,
      finished?.breakMs
    );
    check(
      "休息结束后关闭旧轮次并回到 stopped",
      at500?.state === "stopped" && at500?.round === null,
      { state: at500?.state, round: at500?.round }
    );
    check(
      "休息只结束一次",
      rows.filter((row) => row.event === "break_finished").length === 1,
      rows.filter((row) => row.event === "break_finished").length
    );
  }

  // --- 5. switching applications ---------------------------------------
  {
    const rows = await timeline("switch");
    const away = milestone(rows, "30 s away");
    const debounce = milestone(rows, "10 s back (debounce)");
    const credited = milestone(rows, "11 s back (credited)");

    check(
      "5 离开 30 秒后轮次暂停，原因记为 context_ineligible",
      away?.state === "paused" && away?.pauseReason === "context_ineligible",
      { state: away?.state, pauseReason: away?.pauseReason }
    );
    check(
      "5 离开期间开始累计但没有增加计数",
      away?.focusMs === 110_000,
      away?.focusMs
    );
    check(
      "5 回来后前 10 秒是去抖，仍然不计",
      debounce?.focusMs === 110_000,
      debounce?.focusMs
    );
    check(
      "5 第 11 秒开始计入，只加 1 000 ms",
      credited?.focusMs === 111_000,
      credited?.focusMs
    );
    check(
      "5 来回切换没有换轮次，仍是 round-1",
      credited?.round === "round-1",
      credited?.round
    );
  }

  // --- 6. our own window -----------------------------------------------
  {
    const rows = await timeline("self-window");
    const insideGrace = milestone(rows, "20 s in our own window");
    const pastGrace = milestone(rows, "40 s in our own window");
    const back = milestone(rows, "11 s back in the IDE");

    check(
      "6 自身窗口在 30 秒容忍期内不计时",
      insideGrace?.focusMs === 110_000,
      insideGrace?.focusMs
    );
    check(
      "6 容忍期内轮次保持 running，不算暂停",
      insideGrace?.state === "running" && insideGrace?.pauseReason === null,
      { state: insideGrace?.state, pauseReason: insideGrace?.pauseReason }
    );
    check(
      "6 超过 30 秒容忍期后转为 paused",
      pastGrace?.state === "paused" && pastGrace?.pauseReason === "context_ineligible",
      { state: pastGrace?.state, pauseReason: pastGrace?.pauseReason }
    );
    check(
      "6 整段自身窗口时间里累计时间一秒未动",
      pastGrace?.focusMs === 110_000,
      pastGrace?.focusMs
    );
    check(
      "6 容忍期失效后回到 IDE 必须重新去抖，第 11 秒才计入",
      back?.focusMs === 111_000,
      back?.focusMs
    );
    check(
      "6 自身窗口全程没有换轮次",
      back?.round === "round-1",
      back?.round
    );
  }

  // --- the manual pause -------------------------------------------------
  {
    const rows = await timeline("pause");
    const paused = milestone(rows, "2 min later, context perfect");
    check(
      "暂停期间学习时间完全冻结",
      paused?.focusMs === 110_000,
      paused?.focusMs
    );
    check(
      "环境一直合格也没有自动解除手动暂停",
      paused?.state === "paused" && paused?.pauseReason === "manual_pause",
      { state: paused?.state, pauseReason: paused?.pauseReason }
    );
    const resumed = milestone(rows, "after resume");
    check(
      "只有显式恢复命令才解除手动暂停",
      resumed?.state === "running" && resumed?.pauseReason === null,
      { state: resumed?.state, pauseReason: resumed?.pauseReason }
    );
    check(
      "恢复后的第一拍即计入 1 000 ms",
      resumed?.focusMs === 111_000,
      resumed?.focusMs
    );
  }

  // --- 8. idle at the rest threshold ------------------------------------
  {
    const rows = await timeline("idle");
    const at299 = milestone(rows, "idle 299 s (still study)");
    const at300 = milestone(rows, "idle 300 s (rest)");

    check(
      "8 空闲 299 秒仍算学习，该拍正常计 1 000 ms",
      at299?.state === "running" && at299?.focusMs === 111_000,
      { state: at299?.state, focusMs: at299?.focusMs }
    );
    check(
      "8 空闲达到 300 秒时转为 paused",
      at300?.state === "paused",
      at300?.state
    );
    check(
      "8 进入 rest 的那一拍本身不计时",
      at300?.focusMs === 111_000,
      at300?.focusMs
    );
    check(
      "8 进入 rest 的暂停原因是 context_ineligible",
      at300?.pauseReason === "context_ineligible",
      at300?.pauseReason
    );
  }

  // --- 7 & 9. an unobserved gap ----------------------------------------
  {
    const rows = await timeline("gap");
    const later = milestone(rows, "ten minutes later");
    const after = milestone(rows, "after the fresh debounce");

    check(
      "9 未被采样的 10 分钟没有被补记",
      later?.focusMs === 110_000,
      later?.focusMs
    );
    check(
      "7 断层之后的第一拍被标记为不可用（stale），原因记为 unavailable",
      later?.pauseReason === "unavailable",
      later?.pauseReason
    );
    check(
      "9 断层后必须重新去抖 10 秒才开始计数",
      after?.focusMs === 111_000,
      after?.focusMs
    );
    check(
      "9 断层没有创建新轮次",
      after?.round === "round-1",
      after?.round
    );
  }

  // --- finishing a round ------------------------------------------------
  {
    const rows = await timeline("finish");
    const justAfter = milestone(rows, "just after finishing");
    const later = milestone(rows, "5 min later");

    check(
      "手动结束后当前轮次被关闭",
      justAfter?.round === null && justAfter?.state === "stopped",
      { round: justAfter?.round, state: justAfter?.state }
    );
    check(
      "结束后继续学习会开一个新轮次 round-2，而不是复用 round-1",
      later?.round === "round-2",
      later?.round
    );
    check(
      "新轮次从 0 起算，5 分钟学习全部有效",
      later?.focusMs === 300_000,
      later?.focusMs
    );
  }

  // --- the state table --------------------------------------------------
  {
    const rows = await timeline("boundary");
    const seen = new Set(states(rows).map((row) => row.state));
    check(
      "五态模型：本轮只出现 stopped / running / break_due",
      ["stopped", "running", "break_due"].every((state) => seen.has(state)) &&
        [...seen].every((state) =>
          ["stopped", "running", "paused", "break_due", "on_break"].includes(state)
        ),
      [...seen]
    );
  }
  {
    const rows = await timeline("break");
    const seen = new Set(states(rows).map((row) => row.state));
    check(
      "五态模型：休息场景出现 on_break",
      seen.has("on_break"),
      [...seen]
    );
  }
  {
    const rows = await timeline("pause");
    const seen = new Set(states(rows).map((row) => row.state));
    check("五态模型：手动暂停出现 paused", seen.has("paused"), [...seen]);
  }

  // --- the pause reasons -------------------------------------------------
  {
    const reasons = new Set();
    for (const scenario of ["switch", "gap", "pause"]) {
      const rows = await timeline(scenario);
      for (const row of states(rows)) {
        if (row.pauseReason) reasons.add(row.pauseReason);
      }
    }
    check(
      "暂停原因至少覆盖 context_ineligible / manual_pause / unavailable 三类",
      reasons.has("context_ineligible") && reasons.has("manual_pause") && reasons.has("unavailable"),
      [...reasons]
    );
    // The remaining three are observable only on a real machine: the lock and
    // suspend notifications come from Windows, and the fullscreen DND reason
    // requires an exclusive-fullscreen window in front.
    notTested(
      "暂停原因 session_locked / system_suspended / fullscreen_dnd 的实时触发",
      "需要宿主机真实锁屏、睡眠与全屏独占窗口；本轮仅在单元测试里以注入事件覆盖"
    );
  }

  console.log("");
  console.log(
    `${passed.length}/${checks.length} 通过，${failed.length} 失败，${skipped.length} 未测试`
  );
  if (failed.length || skipped.length) {
    console.log("");
    for (const failure of failed) console.log(`  FAIL ${failure}`);
    for (const note of skipped) console.log(`  SKIP ${note}`);
  }
  process.exit(failed.length ? 1 : 0);
}

main().catch((error) => {
  console.error(error);
  process.exit(2);
});
