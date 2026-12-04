// Day 7.2: the real learning lifecycle, crash recovery and SQLite integrity.
//
// The timer runs on the real wall clock and through the shipping Rust command
// queue. `awareness_debug_force_break_due` only skips the 15-minute wait; the
// resulting reminder, break, skip and finish transitions are the production
// ones. The full 45+5 run is a separate, long-running script so this one can
// finish while that one is still counting.
import { execFile } from "node:child_process";
import { mkdir, stat, writeFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import {
  dataDirFor,
  profileDirFor,
  startApp,
  stopApp,
  wait
} from "./lib/native-app.mjs";
import { launchPreview } from "./lib/browser.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const artifacts = path.join(here, "artifacts", "v04-day7");
await mkdir(artifacts, { recursive: true });

const checks = [];
function record(name, ok, detail = null) {
  checks.push({ name, ok, detail });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` ${JSON.stringify(detail)}` : ""}`);
}

async function step(name, fn) {
  try {
    const detail = await fn();
    record(name, true, detail ?? null);
    return { ok: true, detail };
  } catch (error) {
    record(name, false, { error: String(error?.message ?? error) });
    return { ok: false, error };
  }
}

function invoke(page, command, args = {}) {
  return page.evaluate(
    `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})`
  );
}

function exec(command, args, timeout = 120000) {
  return new Promise((resolve, reject) => {
    execFile(command, args, { timeout, windowsHide: true }, (error, stdout, stderr) => {
      if (error) reject(new Error(`${command}: ${stderr || error.message}`));
      else resolve(stdout);
    });
  });
}

async function snapshot(page) {
  return invoke(page, "awareness_get_snapshot");
}

async function waitForState(page, predicate, description, timeout = 20000) {
  const deadline = Date.now() + timeout;
  let last = null;
  while (Date.now() < deadline) {
    last = await snapshot(page);
    if (predicate(last)) return last;
    await wait(250);
  }
  throw new Error(`timed out waiting for ${description}: ${JSON.stringify(last?.timer)}`);
}

async function waitForDb(file, predicate, description, timeout = 15000) {
  let last = null;
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    try {
      last = await sqliteSummary(file);
      if (predicate(last)) return last;
    } catch {
      // The app may still be opening the file.
    }
    await wait(300);
  }
  throw new Error(`timed out waiting for ${description}: ${JSON.stringify(last)}`);
}

function dbPath(dataDir) {
  return path.join(dataDir, "study-history.sqlite3");
}

async function sqliteSummary(file) {
  const script = [
    "import json,sqlite3,sys",
    "con=sqlite3.connect(sys.argv[1])",
    "cur=con.cursor()",
    "integrity=cur.execute('PRAGMA integrity_check').fetchone()[0]",
    "rows=cur.execute('SELECT session_id,completed_reason,focus_duration_ms FROM rounds ORDER BY ended_at_ms').fetchall()",
    "meta=dict(cur.execute('SELECT key,value FROM meta').fetchall())",
    "print(json.dumps({'integrity':integrity,'rows':rows,'meta':meta}))",
    "con.close()"
  ].join("\n");
  const output = await exec("python", ["-c", script, file], 30000);
  return JSON.parse(output.trim().split(/\r?\n/).pop());
}

async function fileSize(file) {
  try {
    return (await stat(file)).size;
  } catch {
    return 0;
  }
}

async function waitForExit(child, timeout = 20000) {
  if (child.exitCode !== null) return child.exitCode;
  return Promise.race([
    new Promise((resolve) => child.once("exit", (code) => resolve(code))),
    wait(timeout).then(() => Promise.reject(new Error(`process did not exit in ${timeout}ms`)))
  ]);
}

const port = 9471;
const dataDir = dataDirFor("day7-lifecycle");
const profileDir = profileDirFor("day7-lifecycle");
let app = null;
let page = null;
let currentPort = port;
const timeline = [];

function mark(label, value = {}) {
  timeline.push({ at: new Date().toISOString(), label, ...value });
}

try {
  app = await startApp({ dataDir, profileDir, port, headless: true, gpuFallback: true });
  page = await launchPreview({ attach: true, debugPort: port, artifacts });
  await page.waitFor(`!!window.__TAURI_INTERNALS__`, "IPC", 60000);

  const base = await invoke(page, "awareness_get_config");
  const config = {
    ...base,
    focusMinutes: 15,
    breakMinutes: 1,
    idleMinutes: 5,
    fullscreenDnd: true,
    celebrateCompletion: true,
    proactiveMessages: true
  };
  // The sampler builds its tracker config once when it starts, so a settings
  // change is applied by the supported off/on cycle rather than by reaching
  // into the tracker.
  await invoke(page, "awareness_set_config", { config: { ...config, enabled: false } });
  await wait(1200);
  const applied = await invoke(page, "awareness_set_config", { config });
  let appliedSnapshot = null;
  for (let i = 0; i < 40; i += 1) {
    appliedSnapshot = await snapshot(page);
    if (appliedSnapshot.timer.focusTargetMs === 900000) break;
    await wait(250);
  }
  record(
    "config_applies_real_15_1_settings",
    applied.ok === true && appliedSnapshot?.timer?.focusTargetMs === 900000,
    { error: applied.error, focusTargetMs: appliedSnapshot?.timer?.focusTargetMs }
  );

  await step("start_round_break_due_accept_break_and_skip_back_to_running", async () => {
    const started = await invoke(page, "awareness_start_round");
    if (!started.ok) throw new Error(JSON.stringify(started.error));
    const running = await waitForState(page, (s) => s.timer.state === "running", "running");
    const roundId = running.timer.roundId;
    mark("round_started", { roundId });

    await invoke(page, "awareness_debug_force_break_due");
    const due = await waitForState(page, (s) => s.timer.state === "break_due", "break_due");
    mark("break_due", { roundId: due.timer.roundId, pending: due.timer.pendingReminder });

    const accepted = await invoke(page, "awareness_accept_break");
    if (!accepted.ok) throw new Error(JSON.stringify(accepted.error));
    const onBreak = await waitForState(page, (s) => s.timer.state === "on_break", "on_break");
    mark("on_break", { breakRemainingMs: onBreak.timer.breakRemainingMs });
    if (!onBreak.timer.breakRemainingMs || onBreak.timer.breakRemainingMs > 60000)
      throw new Error(`break clock did not start at one minute: ${onBreak.timer.breakRemainingMs}`);

    const skipped = await invoke(page, "awareness_skip_break");
    if (!skipped.ok) throw new Error(JSON.stringify(skipped.error));
    const next = await waitForState(
      page,
      (s) => s.timer.state === "running" && s.timer.roundId !== roundId,
      "a new round after SkipBreak"
    );
    const skippedInfo = await waitForDb(
      dbPath(dataDir),
      (summary) => summary.rows.some((row) => row[1] === "break_skipped"),
      "the break_skipped history row"
    );
    mark("skip_break_round_started", { previous: roundId, next: next.timer.roundId });
    if (!skippedInfo.rows.some((row) => row[1] === "break_skipped"))
      throw new Error(`rows=${JSON.stringify(skippedInfo.rows)}`);

    const finished = await invoke(page, "awareness_finish_round", {
      roundId: next.timer.roundId
    });
    if (!finished.ok) throw new Error(JSON.stringify(finished.error));
    const stopped = await waitForState(
      page,
      (s) => s.storedRounds >= 2,
      "the finished round to reach SQLite"
    );
    const finishedDb = await waitForDb(
      dbPath(dataDir),
      (summary) => summary.rows.some((row) => row[1] === "finished"),
      "the finished history row"
    );
    mark("round_finished", { storedRounds: stopped.storedRounds, last: stopped.timer.lastRound });
    if (!finishedDb.rows.some((row) => row[1] === "finished"))
      throw new Error(`rows=${JSON.stringify(finishedDb.rows)}`);
    return {
      roundId,
      skipRoundId: next.timer.roundId,
      storedRounds: stopped.storedRounds,
      reasons: ["break_skipped", "finished"]
    };
  });

  await step("proactive_messages_can_be_switched_off", async () => {
    const off = await invoke(page, "awareness_set_config", {
      config: { ...config, proactiveMessages: false }
    });
    if (!off.ok || off.snapshot === null) throw new Error(JSON.stringify(off.error));
    const readBack = await invoke(page, "awareness_get_config");
    const on = await invoke(page, "awareness_set_config", {
      config: { ...config, proactiveMessages: true }
    });
    if (readBack.proactiveMessages !== false || !on.ok)
      throw new Error(`proactiveMessages=${readBack.proactiveMessages}`);
    return { off: readBack.proactiveMessages, restored: true };
  });

  await step("dnd_configuration_survives_a_reload", async () => {
    const read = await invoke(page, "awareness_get_config");
    if (!read.fullscreenDnd) throw new Error("fullscreenDnd was lost");
    await page.reload();
    await page.waitFor(`!!window.__TAURI_INTERNALS__`, "IPC after reload", 60000);
    const after = await invoke(page, "awareness_get_config");
    const snap = await snapshot(page);
    if (!after.fullscreenDnd) throw new Error("fullscreenDnd was lost after reload");
    if (snap.storedRounds < 2) throw new Error("history disappeared after reload");
    mark("page_reloaded", { storedRounds: snap.storedRounds });
    return { fullscreenDnd: after.fullscreenDnd, storedRounds: snap.storedRounds };
  });

  await step("a_hard_kill_leaves_an_interrupted_round_that_restart_recovers", async () => {
    const started = await invoke(page, "awareness_start_round");
    if (!started.ok) throw new Error(JSON.stringify(started.error));
    const running = await waitForState(page, (s) => s.timer.state === "running", "running");
    mark("crash_round_started", { roundId: running.timer.roundId });
    // active-round.json is written every 5 s for a round older than 30 s.
    await wait(33000);
    const checkpoint = path.join(dataDir, "active-round.json");
    const checkpointSize = await fileSize(checkpoint);
    if (checkpointSize <= 0) throw new Error("active-round.json was not written");
    await exec("taskkill.exe", ["/F", "/PID", String(app.pid)]);
    await waitForExit(app).catch(() => {});
    app = null;
    page = null;

    currentPort = port + 1;
    app = await startApp({
      dataDir,
      profileDir,
      port: currentPort,
      headless: true,
      gpuFallback: true,
      keepData: true
    });
    page = await launchPreview({ attach: true, debugPort: currentPort, artifacts });
    await page.waitFor(`!!window.__TAURI_INTERNALS__`, "IPC after crash restart", 60000);
    const summary = await waitForDb(
      dbPath(dataDir),
      (value) => value.rows.some((row) => row[1] === "interrupted"),
      "the interrupted round in SQLite",
      45000
    );
    const interrupted = summary.rows.filter((row) => row[1] === "interrupted");
    const recovered = await snapshot(page);
    mark("crash_recovered", { storedRounds: recovered.storedRounds, interrupted: interrupted.length });
    if (interrupted.length !== 1)
      throw new Error(`interrupted rows=${interrupted.length}: ${JSON.stringify(summary.rows)}`);
    return { checkpointSize, storedRounds: recovered.storedRounds, interrupted };
  });

  await step("sqlite_integrity_and_row_shapes_are_valid", async () => {
    const summary = await sqliteSummary(dbPath(dataDir));
    if (summary.integrity !== "ok") throw new Error(`integrity=${summary.integrity}`);
    const reasons = summary.rows.map((row) => row[1]);
    for (const expected of ["break_skipped", "finished", "interrupted"]) {
      if (!reasons.includes(expected)) throw new Error(`missing ${expected}: ${reasons}`);
    }
    if (summary.rows.some((row) => !row[0] || row[2] < 0))
      throw new Error("a row has no session id or a negative duration");
    return { integrity: summary.integrity, rows: summary.rows.length, reasons };
  });
} finally {
  if (app) {
    await stopApp(app, currentPort).catch(() => {});
  }
}

await writeFile(
  path.join(artifacts, "day7-lifecycle-native.json"),
  JSON.stringify(
    {
      capturedAt: new Date().toISOString(),
      dataDir,
      checks,
      timeline,
      passed: checks.filter((check) => check.ok).length,
      total: checks.length
    },
    null,
    2
  )
);
await writeFile(
  path.join(artifacts, "day7-lifecycle-timeline.json"),
  JSON.stringify({ capturedAt: new Date().toISOString(), timeline }, null, 2)
);
const passed = checks.filter((check) => check.ok).length;
console.log(`\n${passed}/${checks.length} checks passed`);
process.exit(passed === checks.length ? 0 : 1);
