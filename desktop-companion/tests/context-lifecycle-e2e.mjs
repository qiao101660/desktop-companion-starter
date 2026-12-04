/**
 * Windows lifecycle acceptance (V0.4 Day 2).
 *
 * Everything here runs against the real thing:
 *
 * - `WTSRegisterSessionNotification` against the real session manager;
 * - a real message-only window on its own thread, receiving real
 *   `WM_WTSSESSION_CHANGE` / `WM_POWERBROADCAST` messages;
 * - the production `ContextService` with the production Windows sensor,
 *   started and stopped repeatedly.
 *
 * Nothing simulates the OS. The probe posts the same messages the session
 * manager would post to the same window, so the decoding, the thread hand-off
 * and the single-task guards are the ones that ship.
 *
 * Run: node tests/context-lifecycle-e2e.mjs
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

const CYCLES = 30;

const checks = [];
const passed = [];
const failed = [];

function check(name, ok, detail) {
  checks.push({ name, ok: Boolean(ok), detail });
  if (ok) passed.push(name);
  else failed.push(`${name}: ${JSON.stringify(detail)}`);
  console.log(`${ok ? "PASS" : "FAIL"}  ${name}${ok ? "" : `  ${JSON.stringify(detail)}`}`);
}

async function build() {
  await execFileAsync("cargo", ["build", "--offline", "--bins", "--features", "acceptance-harness"], {
    cwd: TAURI_DIR,
    timeout: 600_000,
  });
  if (!existsSync(PROBE)) throw new Error("probe binary missing after build");
}

async function run(args, timeout = 120_000) {
  const { stdout } = await execFileAsync(PROBE, args, { timeout });
  return stdout
    .split(/\r?\n/)
    .map((entry) => entry.trim())
    .filter((entry) => entry.startsWith("{"))
    .map((entry) => JSON.parse(entry));
}

/** One JSON object per stage, keyed by its `stage` field. */
function byStage(rows) {
  const map = {};
  for (const row of rows) if (row.stage) map[row.stage] = row;
  return map;
}

async function main() {
  await build();

  // --- 1–3. registration, delivery, unregistration ----------------------
  {
    const stages = byStage(await run(["--lifecycle"], 30_000));

    const started = stages.started;
    check(
      "1 系统会话通知注册成功（非降级模式）",
      started?.registered === true,
      started
    );
    check("1 消息专用窗口句柄非零", Number.isInteger(started?.window) && started.window !== 0, {
      window: started?.window,
    });
    check("1 注册过程未记录 Win32 错误", started?.lastError === null, started?.lastError);

    const received = stages.received;
    const expected = ["lock", "suspend", "resume", "disconnect", "connect", "unlock"];
    check("2 六个生命周期事件全部投递成功", received?.posted === 6, received?.posted);
    check(
      "2 六个事件全部经窗口过程送达，且顺序与发送一致",
      Array.isArray(received?.events) &&
        received.events.length === expected.length &&
        received.events.every((name, index) => name === expected[index]),
      received?.events
    );
    check("2 事件时间戳单调不减", received?.timestampsMonotonic === true, received?.timestampsMonotonic);
    check("2 到达顺序与发送顺序一致（未被重排）", received?.ordered === true, received?.ordered);

    const stopped = stages.stopped;
    check("3 停止后注册已撤销", stopped?.registered === false, stopped?.registered);
    check(
      "3 注册与注销各一次，严格配对",
      stopped?.registrations === 1 && stopped?.unregistrations === 1,
      { registrations: stopped?.registrations, unregistrations: stopped?.unregistrations }
    );
    check("3 重复停止未造成重复注销", stopped?.unregistrations === 1, stopped?.unregistrations);
    check("3 停止后消息循环线程已退出", stopped?.running === false, stopped?.running);
  }

  // --- 4. the callback does not block ----------------------------------
  {
    const [flood] = await run(["--lifecycle-flood", "200"], 60_000);
    check("4 200 次投递全部成功", flood?.posted === 200, flood);
    // The sending thread is the one that would be the UI thread in the app. If
    // the window procedure waited for a consumer, this number would be orders of
    // magnitude larger; the threshold is deliberately generous.
    check(
      "4 回调不等消费者，200 次投递在 100ms 内完成",
      flood?.postMs <= 100,
      { postMs: flood?.postMs }
    );
    check("4 投递的事件全部送达", flood?.delivered === 200, flood?.delivered);
  }

  // --- 5. one sampling task, thirty cycles -----------------------------
  {
    const [stats] = await run(["--service-cycles", String(CYCLES)], 180_000);
    check(
      `5 ${CYCLES} 次启停全部成功启动`,
      stats?.started === CYCLES,
      { started: stats?.started, cycles: stats?.cycles }
    );
    check(
      "5 每次重复启动都被拒绝",
      stats?.duplicatesRefused === CYCLES && stats?.secondStartsAccepted === 0,
      {
        duplicatesRefused: stats?.duplicatesRefused,
        secondStartsAccepted: stats?.secondStartsAccepted,
      }
    );
    check(
      `5 ${CYCLES} 次启停后同时存活的采样任务峰值仍为 1`,
      stats?.peakSamplers === 1,
      stats?.peakSamplers
    );
    check("5 停止后没有遗留采样任务", stats?.liveSamplers === 0, stats?.liveSamplers);
    check(
      "5 每个周期都真的采到了样本（不是空转）",
      stats?.cyclesWithSamples === CYCLES && stats?.samplesTotal > 0,
      { cyclesWithSamples: stats?.cyclesWithSamples, samplesTotal: stats?.samplesTotal }
    );
    check(
      "5 服务在采样期间确实持有已注册的会话通知",
      stats?.sessionRegistered === true,
      stats?.sessionRegistered
    );
    check("5 全部停止后服务不再运行", stats?.running === false, stats?.running);
  }

  // --- 6. one sampling task across instances ---------------------------
  {
    const [twins] = await run(["--service-twins"], 60_000);
    check("6 第一个实例启动成功", twins?.firstStarted === true, twins?.firstStarted);
    check("6 第二个实例被拒绝（进程级守卫生效）", twins?.secondStarted === false, twins?.secondStarted);
    check("6 两个实例并存时峰值仍为 1", twins?.peakSamplers === 1, twins?.peakSamplers);
    check(
      "6 被拒绝的实例一个样本都没采到",
      twins?.firstSamples > 0 && twins?.secondSamples === 0,
      { firstSamples: twins?.firstSamples, secondSamples: twins?.secondSamples }
    );
    check(
      "6 两个实例停止后都不再运行",
      twins?.firstRunning === false && twins?.secondRunning === false,
      { first: twins?.firstRunning, second: twins?.secondRunning }
    );
  }

  console.log("");
  console.log(`${passed.length}/${checks.length} 通过，${failed.length} 失败`);
  if (failed.length) {
    console.log("");
    for (const failure of failed) console.log(`  ${failure}`);
  }
  process.exit(failed.length ? 1 : 0);
}

main().catch((error) => {
  console.error(error);
  process.exit(2);
});
