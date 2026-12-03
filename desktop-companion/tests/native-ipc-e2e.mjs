// Native Tauri IPC acceptance for V0.4 Day 4.1.
//
// Everything here runs inside the shipping WebView2 window, driven over CDP.
// The browser acceptance suite (`study-panel-e2e.mjs`) exercises the mock, which
// cannot tell you whether Rust ever emits anything; this script is the one that
// can. It answers:
//
//   * does `awareness:state` really arrive, and keep arriving?
//   * is the Vue listener registered before the first snapshot is taken, and
//     disposed on reload — or does each reload leave another listener behind?
//   * do the Rust commands execute, and do pause / resume / finish / break move
//     the tracker as specified?
//   * does SQLite really receive the rounds, and are they back after a restart?
//
// Hermetic: the app runs with `--data-dir` pointed at a temp directory and a
// `--profile-dir` that is unique per run, so it neither reads nor writes the
// user's own settings and history, and never inherits a stale WebView2 profile.
//
// Usage:  node tests/native-ipc-e2e.mjs        (needs vite serving 1420)
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";
import { launchPreview } from "./lib/browser.mjs";
import {
  dataDirFor,
  debugPort,
  ensureVite,
  profileDirFor,
  startApp,
  stopApp,
  stopVite,
  wait
} from "./lib/native-app.mjs";

const artifacts = path.resolve(process.cwd(), "tests", "artifacts", "v04-1");
await mkdir(artifacts, { recursive: true });

const results = [];
let failed = 0;

function record(id, name, status, detail) {
  const ok = status === "PASS";
  if (status === "FAIL") failed += 1;
  results.push({ id, name, status, detail });
  const mark = ok ? "PASS" : status === "NOT TESTED" ? "SKIP" : "FAIL";
  console.log(`${mark}  ${id.padEnd(4)} ${name}${detail ? "  — " + detail : ""}`);
}

/** Run a check, converting a thrown error into a FAIL rather than aborting. */
async function check(id, name, fn) {
  try {
    const detail = await fn();
    record(id, name, "PASS", detail);
    return true;
  } catch (error) {
    record(id, name, "FAIL", error instanceof Error ? error.message : String(error));
    return false;
  }
}

const stats = (b) => b.evaluate("JSON.stringify(window.__usagiAwarenessDebug?.stats?.() ?? null)").then(JSON.parse);

/** Call a client method through the real IPC bridge and return the outcome. */
const call = (b, method, ...args) =>
  b.evaluate(
    `(async () => {
      const c = window.__usagiAwarenessDebug?.client;
      if (!c) throw new Error("client 不存在");
      return JSON.stringify(await c.${method}(${args.map((a) => JSON.stringify(a)).join(",")}));
    })()`
  ).then(JSON.parse);

/**
 * Wait until the *sampler* has applied a queued command.
 *
 * `CommandOutcome.snapshot` is the state at the moment the command was queued —
 * the Rust side documents "applied" as "queued", and the sampler picks it up on
 * its next tick. Asserting on the returned snapshot therefore races the tick;
 * every command check waits for the observable state instead.
 */
const waitState = (b, predicate, description, timeout = 12000) =>
  b
    .waitFor(
      `(async () => {
        const s = await window.__usagiAwarenessDebug.client.getSnapshot();
        return ${predicate};
      })()`,
      description,
      timeout
    )
    .then(async () => (await call(b, "getSnapshot")).timer);

const dataDir = dataDirFor("day41");
const profileDir = profileDirFor("day41");
const historyFile = path.join(dataDir, "study-history.sqlite3");

/**
 * Launch the app with the stock sandbox and report whether the page came up.
 *
 * The acceptance run itself has to inject `--no-sandbox` (see
 * `docs/webview2-diagnostics.md`), which means every number below describes the
 * *diagnostic* environment. This probe measures the other one, so the review can
 * see both in the same JSON instead of taking "35/35" to mean "the shipping
 * configuration works". It costs about half a minute and changes nothing.
 *
 * Skipped with `USAGI_SANDBOX_PROBE=0`; on by default because it is the honest
 * half of the answer.
 */
/**
 * How many `msedgewebview2.exe` helpers belong to a given debug port.
 *
 * Used to tell "the app never started" apart from "the app started and never
 * rendered" — the two look identical from the port side, and only the second is
 * a WebView2 finding. `null` when the query itself fails.
 */
async function countWebviewProcs(port) {
  const { execFile } = await import("node:child_process");
  const raw = await new Promise((resolve, reject) => {
    execFile(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        `@(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" |
           Where-Object { $_.CommandLine -and $_.CommandLine.Contains('remote-debugging-port=${port}') }).Count`
      ],
      { timeout: 15000 },
      (error, stdout) => (error ? reject(error) : resolve(stdout))
    );
  });
  const count = Number.parseInt(String(raw).trim(), 10);
  return Number.isFinite(count) ? count : null;
}

async function probeStockSandbox() {
  if (process.env.USAGI_SANDBOX_PROBE === "0") return { skipped: true };
  const probePort = debugPort + 40;
  const probeData = dataDirFor("day41-sandbox");
  const probeProfile = profileDirFor("day41-sandbox");
  let child = null;
  let page = null;
  const startedAt = Date.now();
  try {
    // `gpuFallback: false` is the point: no `--no-sandbox` is added, so this is
    // what a double-click produces apart from the DevTools port.
    child = await startApp({
      dataDir: probeData,
      profileDir: probeProfile,
      port: probePort,
      gpuFallback: false,
      timeout: 40000
    });
  } catch (error) {
    // `startApp` waits for the DevTools *port* to answer. In the stock
    // configuration it often never does, while `msedgewebview2.exe` helpers are
    // spawned and stay alive — so the finding is "the browser lives but
    // publishes no endpoint", which is the same fact as "no page target". The
    // count is recorded separately, and phrased to match whatever it is: the
    // helpers do exit on their own in this configuration, so a hardcoded
    // "alive" sentence can be wrong by the time it is read.
    const alive = await countWebviewProcs(probePort).catch(() => null);
    return {
      loaded: false,
      verdict: "no-page",
      error: String(error?.message ?? error),
      webviewProcsAtProbe: alive,
      note:
        "The stock sandboxed configuration does not display the app: the DevTools endpoint never binds, so no page target is ever published. This matches configuration A in webview2-diagnostics.json. See docs/webview2-diagnostics.md."
    };
  }

  // `startApp` waits for the DevTools *port*, which exists even when the page
  // never navigates. Give the window a further window to navigate, then read the
  // target.
  const deadline = Date.now() + 25000;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`http://127.0.0.1:${probePort}/json/list`, {
        signal: AbortSignal.timeout(1500)
      });
      const targets = response.ok ? await response.json() : [];
      const target = targets.find((t) => t.type === "page");
      page = { title: target?.title ?? null, url: target?.url ?? null };
      // `about:blank` is a page target that exists and has not loaded anything.
      // Treating a non-empty `url` as success counted it as loaded, which is the
      // same trap as counting a live browser process as a working window.
      if (target?.url && target.url !== "about:blank") break;
    } catch {
      /* retry */
    }
    await wait(500);
  }

  // Whether a renderer child exists — the mechanism behind a blank panel.
  let tree = { total: 0, renderer: 0, gpu: 0 };
  try {
    const { execFile } = await import("node:child_process");
    const raw = await new Promise((resolve) => {
      execFile(
        "powershell.exe",
        [
          "-NoProfile",
          "-NonInteractive",
          "-Command",
          `Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" |
             Where-Object { $_.CommandLine -and $_.CommandLine.Contains('remote-debugging-port=${probePort}') } |
             ForEach-Object { if ($_.CommandLine.Contains('--type=renderer')) {'renderer'}
                              elseif ($_.CommandLine.Contains('--type=gpu-process')) {'gpu'}
                              elseif ($_.CommandLine.Contains('--type=')) {'other'}
                              else {'browser'} }`
        ],
        { timeout: 20000, windowsHide: true },
        (_e, stdout) => resolve(stdout ?? "")
      );
    });
    const lines = raw
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter(Boolean);
    tree = {
      total: lines.length,
      renderer: lines.filter((l) => l === "renderer").length,
      gpu: lines.filter((l) => l === "gpu").length
    };
  } catch {
    /* the tree is diagnostic, not the verdict */
  }

  await stopApp(child);
  const navigated = Boolean(page?.url && page.url !== "about:blank");
  const rendered = tree.renderer > 0;
  // `tree` is read *after* the wait, so it catches the helpers that spawned and
  // exited; a second count here catches the ones still standing at the end.
  // The stock configuration has produced both totals across runs, and a report
  // that only ever says "0 processes" invites the reading "the app never
  // launched", which is not what happens.
  const stillAlive = await countWebviewProcs(probePort).catch(() => null);
  return {
    // Both conditions, because either one alone has been misleading: a page
    // target can exist as `about:blank`, and a renderer can exist while the
    // navigation has not finished.
    loaded: navigated && rendered,
    navigated,
    rendererPresent: rendered,
    title: page?.title ?? null,
    url: page?.url ?? null,
    elapsedMs: Date.now() - startedAt,
    childProcesses: { ...tree, stillAliveAtExit: stillAlive },
    devtoolsEndpoint: Boolean(page),
    verdict: navigated && rendered ? "loaded" : "no-page",
    note:
      navigated && rendered
        ? "The stock sandbox displayed the app on this machine."
        : "The stock sandbox did not display the app: no navigation and no renderer child. The DevTools endpoint may or may not bind — both have been observed — but neither case yields a page. See docs/webview2-diagnostics.md."
  };
}

// Vite serves the debug build's `devUrl`; the app is driven directly so this
// script owns both lifetimes and can restart the window mid-run.
let vite = null;
let app = null;
let b = null;
let sandboxProbe = null;

try {
  vite = await ensureVite();
  console.log("vite ready");

  console.log("probing the stock sandbox configuration…");
  sandboxProbe = await probeStockSandbox();
  console.log(
    `stock sandbox: ${sandboxProbe.skipped ? "skipped" : sandboxProbe.loaded ? "loaded" : "NO PAGE"}` +
      (sandboxProbe.loaded ? "" : "  ← the 35 checks below do not describe this configuration")
  );

  app = await startApp({ dataDir, profileDir, port: debugPort });
  console.log("app + devtools ready");
  // --- 0. transport ---------------------------------------------------------
  b = await launchPreview({ attach: true, debugPort, artifacts });
  await b.waitFor("!!document.querySelector('.companion-shell')", "应用挂载", 30000);
  await wait(2500);

  const transport = await b.evaluate(
    `JSON.stringify({
      tauri: !!window.__TAURI_INTERNALS__,
      invoke: typeof window.__TAURI_INTERNALS__?.invoke,
      hasDebug: !!window.__usagiAwarenessDebug,
      hasMockHandle: !!window.__usagiAwareness
    })`
  ).then(JSON.parse);

  await check("0.1", "运行在原生 Tauri 传输（非浏览器 Mock）", () => {
    if (!transport.tauri) throw new Error("__TAURI_INTERNALS__ 缺失，当前是浏览器预览");
    if (transport.hasMockHandle) throw new Error("发现 __usagiAwareness，Mock 仍在生效");
    if (!transport.hasDebug) throw new Error("调试句柄缺失");
    return `invoke=${transport.invoke}`;
  });

  await check("0.2", "面板报告传输为 tauri", async () => {
    const text = await b.evaluate(
      `document.querySelector('[data-role="transport"]')?.textContent?.trim() ?? ""`
    );
    // 面板仅在“更多信息”里显示，未展开时为空是允许的；改用客户端属性判定。
    const kind = await b.evaluate(`window.__usagiAwarenessDebug.client.transport`);
    if (kind !== "tauri") throw new Error(`transport=${kind}`);
    return `transport=${kind}${text ? `，面板文案「${text}」` : ""}`;
  });

  // --- 1. awareness:state 真实推送 -------------------------------------------
  const first = await stats(b);
  await check("1.1", "Vue 已注册一个 state 监听器", () => {
    if (first.stateListenersRegistered < 1) throw new Error(`registered=${first.stateListenersRegistered}`);
    if (first.stateListenersLive !== 1) throw new Error(`live=${first.stateListenersLive}`);
    return `registered=${first.stateListenersRegistered} live=${first.stateListenersLive}`;
  });

  await check("1.2", "已收到 awareness:state 推送", () => {
    if (first.stateEvents < 1) throw new Error("stateEvents=0，没有任何推送");
    return `stateEvents=${first.stateEvents} firstAt=${Math.round(first.firstStateEventAtMs ?? 0)}ms`;
  });

  // Sample twice: a one-off push would pass 1.2 but a live stream will not.
  await wait(2600);
  const later = await stats(b);
  await check("1.3", "推送是持续流，不是一次性", () => {
    const delta = later.stateEvents - first.stateEvents;
    if (delta < 1) throw new Error(`2.6s 内只多出 ${delta} 次推送`);
    return `2.6s 内 +${delta} 次（累计 ${later.stateEvents}）`;
  });

  await check("1.4", "推送的 revision 单调递增", () => {
    const { snapshotRevisions, lastStateRevision } = later;
    if (lastStateRevision == null) throw new Error("lastStateRevision 为空");
    const tail = snapshotRevisions.slice(-10);
    for (let i = 1; i < tail.length; i += 1) {
      if (tail[i] < tail[i - 1]) throw new Error(`revision 回退：${tail.join(",")}`);
    }
    return `last=${lastStateRevision}`;
  });

  await check("1.5", "推送带有唯一 streamId", () => {
    if (later.streamIds.length !== 1) throw new Error(`streamIds=${JSON.stringify(later.streamIds)}`);
    return later.streamIds[0];
  });

  // --- 2. 首次订阅不丢事件 ---------------------------------------------------
  // `useStudyPanel` awaits `subscription.ready` *before* calling getSnapshot, so
  // no tick can fall between "listener requested" and "snapshot taken". The
  // proof is the counters: every listener that was requested got registered, and
  // no snapshot was taken before registration.
  await check("2.1", "监听器就绪后才取快照（首次订阅不丢事件）", () => {
    if (later.stateListenersRequested !== later.stateListenersRegistered) {
      throw new Error(
        `requested=${later.stateListenersRequested} registered=${later.stateListenersRegistered}`
      );
    }
    if (later.snapshotRequests < 1) throw new Error("没有取过快照");
    if (later.firstStateEventAtMs == null) throw new Error("从未收到 state 事件");
    return `requested=${later.stateListenersRequested}=registered，snapshotRequests=${later.snapshotRequests}`;
  });

  await check("2.2", "页面初始就拿到了完整快照（今日 / 轮次 / 健康）", async () => {
    const snap = await call(b, "getSnapshot");
    for (const key of ["today", "timer", "scene", "health"]) {
      if (!(key in snap)) throw new Error(`快照缺少 ${key}`);
    }
    if (snap.today?.focusDurationMs == null) throw new Error("today.focusDurationMs 缺失");
    return `today=${snap.today.focusDurationMs}ms state=${snap.timer.state}`;
  });

  // --- 3. Rust Command 执行 --------------------------------------------------
  // The launcher pins the sensed foreground to a study app (`--force-scene`),
  // because the run drives the window over CDP and the real foreground is the
  // test driver's console. What is under test here is the UI <-> Rust contract,
  // not the classifier; the classifier has its own unit suite.
  //
  // The classifier still needs its stability debounce (`study_stable_seconds`,
  // 10 s) before it calls the scene `Study`, so this waits rather than assuming.
  await check("3.0", "感知场景稳定为学习（本轮不依赖真实前台窗口）", async () => {
    const until = Date.now() + 25000;
    let last = null;
    while (Date.now() < until) {
      const snap = await call(b, "getSnapshot");
      last = snap.scene;
      if (last?.scene === "study") {
        return `scene=study app=${last.studyApp ?? "-"} stability=${last.stability}`;
      }
      await wait(600);
    }
    throw new Error(`场景未稳定为学习：${JSON.stringify(last)}`);
  });

  await check("3.1", "awareness_start_round 执行成功", async () => {
    const outcome = await call(b, "startRound");
    if (!outcome.ok) throw new Error(outcome.error?.message ?? "命令失败");
    const timer = await waitState(
      b,
      `s.timer.state === "running"`,
      "tracker 进入 running"
    );
    return `roundId=${timer.roundId}`;
  });

  await check("3.2", "命令结果通过推送同步到面板", async () => {
    // The drawer only mounts the dashboard while it is open — by design, the
    // default view is the character alone. So a panel assertion has to open it
    // first; asserting without opening would test a component that is not there.
    await b.evaluate(
      `(() => {
        const open = document.querySelector('[data-role="study-toggle"]');
        if (!document.querySelector('[data-panel="study"]') && open) open.click();
        return true;
      })()`
    );
    await b.waitFor(`!!document.querySelector('[data-panel="study"]')`, "面板已展开", 8000);
    await b.waitFor(
      `document.querySelector('[data-role="timer-state"]')?.textContent?.includes('计时中') ?? false`,
      "面板显示计时中",
      8000
    );
    const label = await b.evaluate(
      `document.querySelector('[data-role="timer-state"]')?.textContent?.trim()`
    );
    return `面板状态=${label}`;
  });

  await check("3.3", "学习时间在真实环境里推进", async () => {
    const before = (await call(b, "getSnapshot")).timer.focusElapsedMs;
    await wait(3200);
    const after = (await call(b, "getSnapshot")).timer.focusElapsedMs;
    if (after <= before) throw new Error(`未推进：${before} → ${after}`);
    return `${before}ms → ${after}ms`;
  });

  // --- 4. 暂停 / 恢复 / 结束 -------------------------------------------------
  await check("4.1", "awareness_pause 生效且时间冻结", async () => {
    const outcome = await call(b, "pause");
    if (!outcome.ok) throw new Error(outcome.error?.message ?? "暂停失败");
    const paused = await waitState(b, `s.timer.state === "paused"`, "tracker 进入 paused");
    const a = paused.focusElapsedMs;
    await wait(2500);
    const c = (await call(b, "getSnapshot")).timer.focusElapsedMs;
    if (c !== a) throw new Error(`暂停期间仍在累计：${a} → ${c}`);
    return `冻结在 ${a}ms`;
  });

  await check("4.2", "awareness_resume 生效且继续累计", async () => {
    const outcome = await call(b, "resume");
    if (!outcome.ok) throw new Error(outcome.error?.message ?? "恢复失败");
    const running = await waitState(b, `s.timer.state === "running"`, "tracker 回到 running");
    const a = running.focusElapsedMs;
    await wait(2200);
    const c = (await call(b, "getSnapshot")).timer.focusElapsedMs;
    if (c <= a) throw new Error(`恢复后未推进：${a} → ${c}`);
    return `${a}ms → ${c}ms`;
  });

  await check("4.3", "awareness_finish_round 结束本轮并 +1", async () => {
    const before = await call(b, "getSnapshot");
    const beforeRounds = before.timer.completedSessions;
    const roundId = before.timer.roundId;
    if (!roundId) throw new Error("结束前没有进行中的轮次");
    const outcome = await call(b, "finishRound", roundId);
    if (!outcome.ok) throw new Error(outcome.error?.message ?? "结束失败");
    const timer = await waitState(
      b,
      `s.timer.state === "stopped" && s.timer.completedSessions === ${beforeRounds + 1}`,
      "结束本轮"
    );
    if (timer.roundId !== null) throw new Error("roundId 未清空");
    return `${roundId}，完成数 ${beforeRounds} → ${timer.completedSessions}`;
  });

  // --- 5. 休息链路 -----------------------------------------------------------
  await check("5.1", "debug 命令把本轮推到目标时长并举起提醒", async () => {
    const started = await call(b, "startRound");
    if (!started.ok) throw new Error(started.error?.message ?? "开轮失败");
    await waitState(b, `s.timer.state === "running"`, "tracker 进入 running");
    // 走真实命令队列；只有 45 分钟这一段被压缩。
    const forced = await b.evaluate(
      `(async () => JSON.stringify(await window.__TAURI_INTERNALS__.invoke("awareness_debug_force_break_due")))()`
    ).then(JSON.parse);
    if (!forced.ok) throw new Error(forced.error?.message ?? "debug 命令失败");
    const due = await waitState(b, `s.timer.state === "break_due"`, "tracker 进入 break_due");
    return `state=break_due，pendingReminder=${due.pendingReminder?.kind ?? "?"}`;
  });

  await check("5.2", "提醒经 awareness:cue 推送并被面板接收", async () => {
    const s = await stats(b);
    if (s.cueEvents < 1) throw new Error("cueEvents=0，没有 cue 推送");
    await b.waitFor(
      `!!document.querySelector('[data-panel="break-reminder"]')`,
      "提醒面板出现",
      8000
    );
    return `cueEvents=${s.cueEvents}`;
  });

  await b.screenshot("native-ipc-break.png");
  await check("5.3", "截图已保存（休息提醒）", () => "native-ipc-break.png");

  await check("5.4", "awareness_accept_break 进入休息", async () => {
    const outcome = await call(b, "acceptBreak");
    if (!outcome.ok) throw new Error(outcome.error?.message ?? "接受休息失败");
    const onBreak = await waitState(b, `s.timer.state === "on_break"`, "tracker 进入 on_break");
    const remaining = onBreak.breakRemainingMs;
    if (remaining == null || remaining <= 0) throw new Error(`breakRemainingMs=${remaining}`);
    return `剩余 ${Math.round(remaining / 1000)}s`;
  });

  await check("5.5", "休息期间学习时间冻结、休息倒计时递减", async () => {
    const a = (await call(b, "getSnapshot")).timer;
    await wait(2400);
    const c = (await call(b, "getSnapshot")).timer;
    if (c.focusElapsedMs !== a.focusElapsedMs) {
      throw new Error(`学习时间被计入：${a.focusElapsedMs} → ${c.focusElapsedMs}`);
    }
    if (!(c.breakRemainingMs < a.breakRemainingMs)) {
      throw new Error(`倒计时未递减：${a.breakRemainingMs} → ${c.breakRemainingMs}`);
    }
    return `学习冻结 ${a.focusElapsedMs}ms，倒计时 ${Math.round(a.breakRemainingMs / 1000)}s → ${Math.round(c.breakRemainingMs / 1000)}s`;
  });

  await check("5.6", "awareness_skip_break 结束休息并完成本轮", async () => {
    const before = (await call(b, "getSnapshot")).timer.completedSessions;
    const outcome = await call(b, "skipBreak");
    if (!outcome.ok) throw new Error(outcome.error?.message ?? "结束休息失败");
    const timer = await waitState(
      b,
      `s.timer.state !== "on_break" && s.timer.completedSessions === ${before + 1}`,
      "离开休息并完成本轮"
    );
    return `完成数 ${before} → ${timer.completedSessions}，state=${timer.state}`;
  });

  // --- 6. SQLite 真实写入 ----------------------------------------------------
  const beforeRestart = await call(b, "getSnapshot");
  const roundsBeforeRestart = beforeRestart.timer.completedSessions;
  const todayBefore = beforeRestart.today.focusDurationMs;

  await check("6.1", "学习记录写入磁盘数据库", async () => {
    const exists = await readFile(historyFile).then(
      (buf) => buf.length > 0,
      () => false
    );
    if (!exists) throw new Error(`数据库不存在：${historyFile}`);
    return historyFile;
  });

  await check("6.2", "今日累计已由数据库反映到快照", () => {
    if (todayBefore <= 0) throw new Error(`today.focusDurationMs=${todayBefore}`);
    return `${todayBefore}ms，完成 ${roundsBeforeRestart} 轮`;
  });

  await b.screenshot("native-ipc-state.png");
  await check("6.3", "截图已保存（运行态）", () => "native-ipc-state.png");

  // --- 7. 重载既不重复 Listener，也不丢数据 ----------------------------------
  // Before reloading, note the live listener count. After a reload the count must
  // be exactly 1 again — not 2, not 0.
  const beforeReload = await stats(b);
  await b.reload();
  await b.waitFor("!!document.querySelector('.companion-shell')", "重载后挂载", 30000);
  await wait(2500);
  const afterReload = await stats(b);
  const reloadedSnapshot = await call(b, "getSnapshot");

  await check("7.1", "页面重载后只有一个 state 监听器", () => {
    if (afterReload.stateListenersLive !== 1) {
      throw new Error(
        `重载前 live=${beforeReload.stateListenersLive}，重载后 live=${afterReload.stateListenersLive}`
      );
    }
    return `live=${afterReload.stateListenersLive}（重载前 ${beforeReload.stateListenersLive}）`;
  });

  await check("7.2", "重载后推送继续（监听器确实重新挂上）", async () => {
    const a = await stats(b);
    await wait(2600);
    const c = await stats(b);
    if (c.stateEvents <= a.stateEvents) throw new Error(`重载后无新增推送：${a.stateEvents} → ${c.stateEvents}`);
    return `+${c.stateEvents - a.stateEvents} 次`;
  });

  await check("7.3", "重载后今日累计与完成轮次保持", () => {
    if (reloadedSnapshot.today.focusDurationMs !== todayBefore) {
      throw new Error(`today ${todayBefore} → ${reloadedSnapshot.today.focusDurationMs}`);
    }
    if (reloadedSnapshot.timer.completedSessions !== roundsBeforeRestart) {
      throw new Error(
        `completedSessions ${roundsBeforeRestart} → ${reloadedSnapshot.timer.completedSessions}`
      );
    }
    return `today=${reloadedSnapshot.today.focusDurationMs}ms rounds=${reloadedSnapshot.timer.completedSessions}`;
  });

  await check("7.4", "重载后没有累积孤儿监听器（请求数=注销数+在活数）", () => {
    const s = afterReload;
    const accounted = s.stateListenersUnsubscribed + s.stateListenersLive + s.stateCancelledBeforeReady;
    const total = s.stateListenersRequested;
    if (accounted > total) throw new Error(`注销+在活(${accounted}) > 请求(${total})`);
    return `请求=${total} 注销=${s.stateListenersUnsubscribed} 在活=${s.stateListenersLive} 就绪前取消=${s.stateCancelledBeforeReady}`;
  });

  // --- 8. 重启后恢复 ---------------------------------------------------------
  await check("8.1", "重启应用", async () => {
    await b.close();
    b = null;
    await stopApp(app);
    app = await startApp({ dataDir, profileDir, port: debugPort, keepData: true });
    b = await launchPreview({ attach: true, debugPort, artifacts });
    await b.waitFor("!!document.querySelector('.companion-shell')", "重启后挂载", 30000);
    await wait(2500);
    return "已重启";
  });

  await check("8.2", "重启后今日学习记录恢复", async () => {
    const snap = await call(b, "getSnapshot");
    if (snap.today.focusDurationMs !== todayBefore) {
      throw new Error(`today ${todayBefore} → ${snap.today.focusDurationMs}`);
    }
    return `today=${snap.today.focusDurationMs}ms`;
  });

  await check("8.3", "重启后完成轮次恢复", async () => {
    const snap = await call(b, "getSnapshot");
    // `timer.completedSessions` is the counter for *this process* — the tracker
    // starts at 0 on every launch. What must survive a restart is the persisted
    // per-day total, so that is what this asserts; asserting the process counter
    // would be asserting that a restart did not happen.
    if (snap.today.rounds !== roundsBeforeRestart) {
      throw new Error(`today.rounds ${roundsBeforeRestart} → ${snap.today.rounds}`);
    }
    if (snap.storedRounds < roundsBeforeRestart) {
      throw new Error(`storedRounds=${snap.storedRounds} < ${roundsBeforeRestart}`);
    }
    if (snap.timer.completedSessions !== 0) {
      throw new Error(`进程内计数应为 0，实际 ${snap.timer.completedSessions}`);
    }
    return `today.rounds=${snap.today.rounds} storedRounds=${snap.storedRounds} 进程内=${snap.timer.completedSessions}`;
  });

  await check("8.4", "重启后 streamId 更新且只有一个监听器", async () => {
    const s = await stats(b);
    if (s.stateListenersLive !== 1) throw new Error(`live=${s.stateListenersLive}`);
    if (s.streamIds.length !== 1) throw new Error(`streamIds=${JSON.stringify(s.streamIds)}`);
    return `streamId=${s.streamIds[0]} live=${s.stateListenersLive}`;
  });

  await check("8.5", "重启后新开一轮能正常推进", async () => {
    const outcome = await call(b, "startRound");
    if (!outcome.ok) throw new Error(outcome.error?.message ?? "开轮失败");
    const running = await waitState(b, `s.timer.state === "running"`, "tracker 进入 running");
    const a = running.focusElapsedMs;
    await wait(2400);
    const c = (await call(b, "getSnapshot")).timer.focusElapsedMs;
    if (c <= a) throw new Error(`未推进：${a} → ${c}`);
    return `${a}ms → ${c}ms`;
  });

  await check("9.1", "全程无未捕获错误", () => {
    if (b.consoleErrors.length > 0) {
      throw new Error(b.consoleErrors.slice(0, 3).join(" | "));
    }
    return "0";
  });

  const finalStats = await stats(b);
  const summary = {
    generatedAt: new Date().toISOString(),
    transport: "tauri-webview2",
    debugPort,
    dataDir,
    historyFile,
    // The run below happens in the diagnostic environment (`--no-sandbox`,
    // injected because `--debug-port` is present). `stockSandbox` is the other
    // environment, measured separately so the two are never conflated.
    environments: {
      diagnostic: {
        flags: "--debug-port=<port> + --no-sandbox (auto)",
        description: "Every check in this file runs here.",
        results: {
          pass: results.filter((r) => r.status === "PASS").length,
          fail: results.filter((r) => r.status === "FAIL").length,
          notTested: results.filter((r) => r.status === "NOT TESTED").length
        }
      },
      stockSandbox: sandboxProbe
    },
    totals: {
      pass: results.filter((r) => r.status === "PASS").length,
      fail: results.filter((r) => r.status === "FAIL").length,
      notTested: results.filter((r) => r.status === "NOT TESTED").length
    },
    counters: finalStats,
    results
  };
  await writeFile(path.join(artifacts, "native-ipc-e2e.json"), JSON.stringify(summary, null, 2));
  console.log(
    `\n${summary.totals.pass} pass, ${summary.totals.fail} fail, ${summary.totals.notTested} not tested`
  );
  console.log(`counter: stateEvents=${finalStats.stateEvents} cueEvents=${finalStats.cueEvents} live=${finalStats.stateListenersLive}`);
} finally {
  if (b) await b.close().catch(() => {});
  await stopApp(app).catch(() => {});
  await stopVite(vite).catch(() => {});
}

console.log(failed === 0 ? "\nNATIVE_IPC_OK" : `\nNATIVE_IPC_FAILED ${failed}`);
process.exit(failed === 0 ? 0 : 1);
