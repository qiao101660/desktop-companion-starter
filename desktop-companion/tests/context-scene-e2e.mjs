/**
 * Scene classification acceptance (V0.4 Day 2).
 *
 * The classifier's rules are timed in minutes, so most of them cannot be
 * exercised by sitting and waiting. Each boundary is therefore replayed through
 * the *real* classifier on a mock clock by the probe, and the numbers printed
 * here are the classifier's own verdicts, not a reimplementation of them.
 *
 * Two things are deliberately real rather than scripted:
 *
 * - the live section at the end samples the actual foreground once per second
 *   and feeds the actual sensor reading to the actual classifier;
 * - "a maximised window is not fullscreen", "multi-monitor" and "mixed DPI" are
 *   geometry questions answered by the Day 1.1 suite (`context-fullscreen-e2e`),
 *   which must stay green; they are not re-faked here.
 *
 * Run: node tests/context-scene-e2e.mjs
 */
import { execFile } from "node:child_process";
import { existsSync } from "node:fs";
import { readFile } from "node:fs/promises";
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
 * Reported separately from a failure so "we could not test this" never hides
 * behind "this passed".
 */
function notTested(name, reason) {
  skipped.push(`${name}: ${reason}`);
  console.log(`SKIP  ${name}  ${reason}`);
}

async function build() {
  await execFileAsync("cargo", ["build", "--offline", "--bins", "--features", "acceptance-harness"], {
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

async function run(args, timeout = 60_000) {
  const { stdout } = await execFileAsync(PROBE, args, { timeout });
  return parseLines(stdout);
}

/** Verdicts only: lifecycle events are reported on the same stream. */
async function timeline(scenario) {
  const rows = await run(["--scene-timeline", "--scenario", scenario]);
  return {
    verdicts: rows.filter((row) => row.scene !== undefined),
    events: rows.filter((row) => row.event !== undefined),
  };
}

const at = (verdicts, seconds) => verdicts.find((row) => row.atMs === seconds * 1000);

/**
 * The locked-session observation recorded on the real machine.
 *
 * Not a fixture the tests are written against — it is a transcript of what the
 * probe actually printed when this machine locked itself mid-development, kept
 * so the finding can be re-checked on a run where nobody happens to lock.
 */
async function readObservation() {
  try {
    const raw = await readFile(
      path.join(HERE, "artifacts", "context", "locked-session-observation.json"),
      "utf8"
    );
    return JSON.parse(raw);
  } catch {
    return null;
  }
}

async function main() {
  await build();

  // --- 1. the debounce boundary: 8 s is not study, 10 s is --------------
  {
    const { verdicts } = await timeline("debounce");
    check("1 时间线覆盖 0–10 秒共 11 个采样", verdicts.length === 11, verdicts.length);
    check(
      "1 第 8 秒仍未达去抖阈值，不进入学习",
      at(verdicts, 8)?.scene === "idle" && at(verdicts, 8).stable === false,
      at(verdicts, 8)
    );
    check(
      "1 第 9 秒仍未进入学习",
      at(verdicts, 9)?.scene === "idle",
      at(verdicts, 9)
    );
    check(
      "1 第 10 秒进入 study 且判定为稳定",
      at(verdicts, 10)?.scene === "study" &&
        at(verdicts, 10).reason === "stable_study_app" &&
        at(verdicts, 10).stable === true,
      at(verdicts, 10)
    );
    check(
      "1 进入学习的那一拍才首次允许计时",
      at(verdicts, 10).studyAllowed === true && at(verdicts, 10).accruableMs === 1000,
      { studyAllowed: at(verdicts, 10).studyAllowed, accruableMs: at(verdicts, 10).accruableMs }
    );
    const before = verdicts.filter((row) => row.atMs < 10_000);
    check(
      "1 去抖期内一秒都不补记（0–9 秒计时全部为 0）",
      before.length === 10 && before.every((row) => row.accruableMs === 0),
      before.map((row) => row.accruableMs)
    );
  }

  // --- 2. switching inside the whitelist --------------------------------
  {
    const { verdicts } = await timeline("switch");
    const switched = at(verdicts, 11);
    check(
      "2 白名单之间切换的当拍仍是 study，稳定性不被重置",
      switched?.scene === "study" &&
        switched.reason === "study_app_switched" &&
        switched.stable === true,
      switched
    );
    check(
      "2 切换当拍不计时间（该区间横跨两个应用）",
      switched?.studyAllowed === false && switched.accruableMs === 0,
      { studyAllowed: switched?.studyAllowed, accruableMs: switched?.accruableMs }
    );
    check(
      "2 切换后上下文即刻指向新应用",
      switched?.studyApp === "clion" && at(verdicts, 10).studyApp === "vscode",
      { before: at(verdicts, 10).studyApp, after: switched?.studyApp }
    );
    check(
      "2 切换后的下一拍恢复计时，无需重新去抖",
      at(verdicts, 12)?.scene === "study" && at(verdicts, 12).accruableMs === 1000,
      at(verdicts, 12)
    );
    check(
      "2 非白名单应用当拍立即失去学习资格",
      at(verdicts, 13)?.scene === "idle" &&
        at(verdicts, 13).reason === "no_qualifying_window" &&
        at(verdicts, 13).accruableMs === 0,
      at(verdicts, 13)
    );
    const back = verdicts.filter((row) => row.atMs >= 14_000 && row.atMs <= 23_000);
    check(
      "2 从非白名单回到学习应用必须重新去抖（14–23 秒为 idle）",
      back.length === 10 && back.every((row) => row.scene === "idle"),
      back.map((row) => row.scene)
    );
    check(
      "2 重新满 10 秒后恢复学习",
      at(verdicts, 24)?.scene === "study" && at(verdicts, 24).stable === true,
      at(verdicts, 24)
    );
  }

  // --- 3. the 30 s self-window tolerance --------------------------------
  {
    const { verdicts } = await timeline("self-window");
    const inside = verdicts.filter((row) => row.atMs >= 11_000 && row.atMs <= 41_000);
    check(
      "3 自身窗口在前 30 秒内保留学习上下文（场景仍为 study）",
      inside.length === 31 && inside.every((row) => row.scene === "study"),
      inside.map((row) => row.scene)
    );
    check(
      "3 自身窗口的交互时间一律不计入学习",
      inside.every((row) => row.accruableMs === 0 && row.studyAllowed === false),
      inside.map((row) => row.accruableMs)
    );
    check(
      "3 恰好 30 秒仍在容忍期内",
      at(verdicts, 41)?.selfWindow === "within_grace" && at(verdicts, 41).heldMs === 30_000,
      at(verdicts, 41)
    );
    check(
      "3 31 秒越界，上下文被丢弃",
      at(verdicts, 42)?.selfWindow === "beyond_grace" &&
        at(verdicts, 42).scene === "idle" &&
        at(verdicts, 42).reason === "self_window_expired",
      at(verdicts, 42)
    );
    const relearn = verdicts.filter((row) => row.atMs >= 43_000 && row.atMs <= 52_000);
    check(
      "3 越界后回到学习应用必须重新积累 10 秒（43–52 为 idle）",
      relearn.length === 10 && relearn.every((row) => row.scene === "idle"),
      relearn.map((row) => row.scene)
    );
    check(
      "3 重新满 10 秒后恢复学习",
      at(verdicts, 53)?.scene === "study",
      at(verdicts, 53)
    );
  }

  // --- 4. the 299 s / 300 s idle boundary -------------------------------
  {
    const { verdicts } = await timeline("idle");
    check(
      "4 空闲 299 秒仍属学习（不进入休息）",
      at(verdicts, 11)?.scene === "study" &&
        at(verdicts, 11).accruableMs === 1000,
      at(verdicts, 11)
    );
    check(
      "4 空闲 300 秒进入 rest",
      at(verdicts, 12)?.scene === "rest" && at(verdicts, 12).reason === "idle_threshold",
      at(verdicts, 12)
    );
    check(
      "4 空闲 301 秒仍是 rest",
      at(verdicts, 13)?.scene === "rest",
      at(verdicts, 13)
    );
    check(
      "4 休息期间不计时间",
      at(verdicts, 12).accruableMs === 0 && at(verdicts, 13).accruableMs === 0,
      { at300: at(verdicts, 12).accruableMs, at301: at(verdicts, 13).accruableMs }
    );
    const back = verdicts.filter((row) => row.atMs >= 14_000 && row.atMs <= 23_000);
    check(
      "4 用户回来后需要重新去抖（14–23 秒为 idle）",
      back.length === 10 && back.every((row) => row.scene === "idle"),
      back.map((row) => row.scene)
    );
    check(
      "4 重新满 10 秒后恢复学习",
      at(verdicts, 24)?.scene === "study",
      at(verdicts, 24)
    );
  }

  // --- 5. fullscreen entry and exit ------------------------------------
  {
    const { verdicts } = await timeline("fullscreen");
    check(
      "5 全屏当拍立即进入 dnd",
      at(verdicts, 11)?.scene === "dnd" && at(verdicts, 11).reason === "fullscreen",
      at(verdicts, 11)
    );
    check(
      "5 全屏当拍不计时间",
      at(verdicts, 11).accruableMs === 0 && at(verdicts, 11).studyAllowed === false,
      { accruableMs: at(verdicts, 11).accruableMs }
    );
    check(
      "5 退出全屏后第 1 个静默采样仍为 dnd（settling）",
      at(verdicts, 12)?.scene === "dnd" &&
        at(verdicts, 12).reason === "fullscreen_settling",
      at(verdicts, 12)
    );
    check(
      "5 第 2 个静默采样解除自动 dnd",
      at(verdicts, 13)?.scene !== "dnd" && at(verdicts, 13).reason !== "fullscreen_settling",
      at(verdicts, 13)
    );
    check(
      "5 解除 dnd 后不直接回到 study，需重新去抖",
      at(verdicts, 13)?.scene === "idle",
      at(verdicts, 13)
    );
    check(
      "5 重新满 10 秒后恢复学习",
      at(verdicts, 23)?.scene === "study",
      at(verdicts, 23)
    );
    // Geometry questions live in their own suite; this records the hand-off so
    // nobody reads this file as covering them.
    notTested(
      "5 普通最大化不误判 / 多显示器 / 混合 DPI",
      "几何判定由 context-fullscreen-e2e.mjs 的真实窗口回归覆盖"
    );
  }

  // --- 6. unknown, unreadable and stale samples ------------------------
  {
    const { verdicts } = await timeline("anomaly");
    check(
      "6 前台无法识别时场景为 unavailable",
      at(verdicts, 11)?.scene === "unavailable" &&
        at(verdicts, 11).reason === "sensor_unavailable",
      at(verdicts, 11)
    );
    check(
      "6 空闲计数读不到时不当作「刚有输入」",
      at(verdicts, 12)?.scene === "unavailable" &&
        at(verdicts, 12).reason === "sensor_unavailable",
      at(verdicts, 12)
    );
    check(
      "6 异常期间一秒都不补记",
      at(verdicts, 11).accruableMs === 0 && at(verdicts, 12).accruableMs === 0,
      { at11: at(verdicts, 11).accruableMs, at12: at(verdicts, 12).accruableMs }
    );
    check(
      "6 10 分钟采样空洞被判为不可信，场景 unavailable",
      at(verdicts, 612)?.scene === "unavailable" &&
        at(verdicts, 612).reason === "stale_sample",
      at(verdicts, 612)
    );
    check(
      "6 空洞不产生任何补记时间",
      at(verdicts, 612).accruableMs === 0,
      at(verdicts, 612).accruableMs
    );
    const relearn = verdicts.filter((row) => row.atMs >= 613_000 && row.atMs <= 622_000);
    check(
      "6 空洞之后需要重新去抖（613–622 为 idle）",
      relearn.length === 10 && relearn.every((row) => row.scene === "idle"),
      relearn.map((row) => row.scene)
    );
    check(
      "6 空洞之后重新满 10 秒恢复学习",
      at(verdicts, 623)?.scene === "study",
      at(verdicts, 623)
    );
  }

  // --- 7. priority: lock outranks fullscreen and idle ------------------
  {
    const { verdicts, events } = await timeline("priority");
    check(
      "7 时间线包含 lock 与 unlock 两个生命周期事件",
      events.length === 2 &&
        events[0].event === "lock" &&
        events[1].event === "unlock",
      events
    );
    check(
      "7 锁屏前的采样是 study",
      at(verdicts, 10)?.scene === "study",
      at(verdicts, 10)
    );
    check(
      "7 锁屏后即使同时全屏且空闲 400 秒，也只报 paused",
      at(verdicts, 11)?.scene === "paused" &&
        at(verdicts, 11).reason === "session_inactive" &&
        at(verdicts, 11).accruableMs === 0,
      at(verdicts, 11)
    );
    check(
      "7 锁屏期间持续 paused",
      at(verdicts, 12)?.scene === "paused",
      at(verdicts, 12)
    );
    const staleAfterUnlock = verdicts.filter((row) => row.reason === "stale_sample");
    check(
      "7 解锁当拍的样本被判为过期，不用于恢复场景",
      staleAfterUnlock.length === 1 && staleAfterUnlock[0].atMs === 12_000,
      staleAfterUnlock
    );
    check(
      "7 解锁后第一个新鲜样本被接受（不再 unavailable/paused）",
      at(verdicts, 13)?.scene === "idle" && at(verdicts, 13).reason === "no_qualifying_window",
      at(verdicts, 13)
    );
    check(
      "7 恢复后不直接回到 study，需要重新去抖",
      at(verdicts, 13)?.studyAllowed === false && at(verdicts, 13).accruableMs === 0,
      at(verdicts, 13)
    );
  }

  // --- 8. live end-to-end ----------------------------------------------
  {
    const rows = await run(["--once"], 30_000);
    const live = rows.find((row) => row.foreground !== undefined);
    check("8 实时采样读到前台窗口", live?.foreground?.kind !== undefined, live?.foreground);
    check("8 实时空闲计数可读（idleKnown 为真）", live?.idleKnown === true, live?.idleKnown);
    check("8 实时采样带有时间戳与会话状态", live?.atMs > 0 && live?.session !== undefined, {
      atMs: live?.atMs,
      session: live?.session,
    });
    // The session state must come from the OS, not from an assumption. "unknown"
    // here means the query failed, which would silently disable every rule that
    // depends on knowing whether anybody is present.
    check(
      "8 实时会话状态由系统查询得出（非 unknown）",
      ["active", "locked", "suspended"].includes(live?.session),
      live?.session
    );

    const once = await run(["--scene-once"], 30_000);
    const liveVerdict = once.find((row) => row.scene !== undefined);
    check(
      "8 实时传感器读数可被真实分类器直接消费",
      liveVerdict?.scene !== undefined && liveVerdict.accruableMs === 0,
      liveVerdict
    );
    if (live?.session === "locked") {
      // A locked machine is a real, unplanned test of rule 8: the scene must be
      // paused even though the lock screen itself is a fullscreen window. Before
      // the session state was sampled from the OS this reported dnd/fullscreen,
      // which is DND for the wrong reason and would have been invisible.
      check(
        "8 锁屏时即使锁屏界面占满屏幕，也只报 paused 不报 dnd",
        liveVerdict?.scene === "paused" && liveVerdict.reason === "session_inactive",
        liveVerdict
      );
    } else {
      // Not locked right now, so assert the observation that was recorded when
      // it was. This keeps the finding checkable on every run instead of
      // depending on the machine happening to be locked.
      const recorded = await readObservation();
      check(
        "8 锁屏优先于全屏（按记录的实机观测核对）",
        recorded?.before?.verdict?.scene === "dnd" &&
          recorded.before.verdict.reason === "fullscreen" &&
          recorded?.after?.verdict?.scene === "paused" &&
          recorded.after.verdict.reason === "session_inactive" &&
          recorded.after.sample.fullscreen === true &&
          recorded.after.sample.session === "locked",
        recorded
          ? { before: recorded.before.verdict, after: recorded.after.verdict }
          : "evidence file missing"
      );
      notTested(
        "8 此刻锁屏的实时验证",
        `运行时会话状态为 ${live?.session}，已用实机记录代替`
      );
    }

    // Twelve seconds of live sampling: enough for the ten second debounce to
    // fire if the same study application stays in front.
    const timelineRows = await run(["--live-scene", "--seconds", "12"], 60_000);
    const samples = timelineRows.filter((row) => row.foreground !== undefined);
    const verdicts = timelineRows.filter((row) => row.scene !== undefined);
    const kinds = new Set(samples.map((row) => row.foreground.kind));
    const apps = new Set(samples.map((row) => row.foreground.id ?? null));

    if (samples.length < 10) {
      notTested("8 实时去抖", `只采到 ${samples.length} 个样本`);
    } else if (kinds.size === 1 && kinds.has("study") && apps.size === 1) {
      const firstStable = verdicts.find((row) => row.stable === true);
      check(
        "8 实时前台稳定为学习应用时，第 10 秒后进入 study",
        firstStable !== undefined && firstStable.atMs - verdicts[0].atMs >= 9_000,
        { firstStable: firstStable?.atMs, first: verdicts[0].atMs }
      );
      check(
        "8 实时去抖期间不补记时间",
        verdicts.filter((row) => row.stable !== true).every((row) => row.accruableMs === 0),
        verdicts.filter((row) => row.stable !== true).map((row) => row.accruableMs)
      );
    } else if (kinds.size === 1 && !kinds.has("study")) {
      check(
        "8 实时前台为非学习应用时全程不进入 study",
        verdicts.every((row) => row.scene !== "study" && row.accruableMs === 0),
        verdicts.map((row) => row.scene)
      );
    } else {
      notTested(
        "8 实时去抖",
        `采样期间前台发生变化（kind=${[...kinds].join("/")}, app=${[...apps].join("/")}）`
      );
    }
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
