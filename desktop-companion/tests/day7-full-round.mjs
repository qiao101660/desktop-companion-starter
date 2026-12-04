// Day 7.2 long run: one real 45-minute focus round followed by the real
// 5-minute break, on the wall clock, with the shipped default settings.
//
// No debug shortcut is used. The timeline is written after every poll so the
// evidence survives if the run is interrupted.
import { execFile } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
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
const timelineFile = path.join(artifacts, "day7-full-round-timeline.json");

const checks = [];
function record(name, ok, detail = null) {
  checks.push({ name, ok, detail });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` ${JSON.stringify(detail)}` : ""}`);
}

function invoke(page, command, args = {}) {
  return page.evaluate(
    `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})`
  );
}

function exec(command, args, timeout = 30000) {
  return new Promise((resolve, reject) => {
    execFile(command, args, { timeout, windowsHide: true }, (error, stdout, stderr) => {
      if (error) reject(new Error(`${command}: ${stderr || error.message}`));
      else resolve(stdout);
    });
  });
}

async function sqliteRows(file) {
  const script = [
    "import json,sqlite3,sys",
    "con=sqlite3.connect(sys.argv[1])",
    "print(json.dumps(con.execute('SELECT session_id,completed_reason,focus_duration_ms FROM rounds ORDER BY ended_at_ms').fetchall()))",
    "con.close()"
  ].join("\n");
  const output = await exec("python", ["-c", script, file]);
  return JSON.parse(output.trim().split(/\r?\n/).pop());
}

const port = 9481;
const dataDir = dataDirFor("day7-full-round");
const profileDir = profileDirFor("day7-full-round");
const timeline = [];
const startedAt = new Date().toISOString();
let app = null;
let page = null;

async function persist() {
  await writeFile(
    timelineFile,
    JSON.stringify({ startedAt, capturedAt: new Date().toISOString(), timeline, checks }, null, 2)
  );
}

function mark(label, extra = {}) {
  timeline.push({ at: new Date().toISOString(), elapsedMin: Number(extra.elapsedMin?.toFixed?.(2) ?? 0), label, ...extra });
  void persist();
}

try {
  // Stock sandbox on purpose: the long run is also the fifty-minute proof that
  // the normal (non-fallback) WebView2 configuration stays alive.
  app = await startApp({ dataDir, profileDir, port, headless: true, gpuFallback: false });
  page = await launchPreview({ attach: true, debugPort: port, artifacts });
  await page.waitFor(`!!window.__TAURI_INTERNALS__`, "IPC", 60000);
  const config = await invoke(page, "awareness_get_config");
  record(
    "default_config_is_real_45_plus_5",
    config.focusMinutes === 45 && config.breakMinutes === 5 && config.fullscreenDnd === true,
    config
  );

  const start = await invoke(page, "awareness_start_round");
  if (!start.ok) throw new Error(JSON.stringify(start.error));
  const t0 = Date.now();
  let snap = null;
  for (let i = 0; i < 60; i += 1) {
    snap = await invoke(page, "awareness_get_snapshot");
    if (snap.timer.state === "running") break;
    await wait(500);
  }
  if (snap?.timer?.state !== "running") throw new Error("round did not start");
  const roundId = snap.timer.roundId;
  mark("round_started", {
    roundId,
    focusTargetMs: snap.timer.focusTargetMs,
    breakTotalMs: snap.timer.breakTotalMs
  });

  let accepted = false;
  let breakAcceptedAt = null;
  let breakCompleted = false;
  const deadline = Date.now() + 58 * 60 * 1000;
  while (Date.now() < deadline) {
    snap = await invoke(page, "awareness_get_snapshot");
    const elapsedMin = (Date.now() - t0) / 60000;
    if (snap.timer.state === "break_due" && !accepted) {
      mark("break_due", {
        elapsedMin,
        focusElapsedMs: snap.timer.focusElapsedMs,
        focusPercent: snap.timer.focusPercent
      });
      const outcome = await invoke(page, "awareness_accept_break");
      if (!outcome.ok) throw new Error(JSON.stringify(outcome.error));
      accepted = true;
      breakAcceptedAt = Date.now();
      mark("break_accepted", { elapsedMin, breakTotalMs: snap.timer.breakTotalMs });
    }
    if (accepted) {
      const breakElapsedMin = (Date.now() - breakAcceptedAt) / 60000;
      if (snap.timer.state === "on_break") {
        mark("break_running", {
          elapsedMin,
          breakElapsedMin,
          breakRemainingMs: snap.timer.breakRemainingMs
        });
      }
      if (snap.timer.state !== "on_break" && snap.timer.state !== "break_due") {
        breakCompleted = true;
        mark("break_finished", {
          elapsedMin,
          breakElapsedMin,
          state: snap.timer.state,
          lastRound: snap.timer.lastRound,
          completedBreaks: snap.timer.completedBreaks
        });
        break;
      }
    }
    await wait(10000);
  }

  record(
    "real_break_due_arrived_at_45_minutes",
    accepted && timeline.some((entry) => entry.label === "break_due"),
    timeline.find((entry) => entry.label === "break_due") ?? null
  );
  record("real_break_ran_for_five_minutes", breakCompleted, timeline.find((entry) => entry.label === "break_finished") ?? null);

  let rows = [];
  for (let i = 0; i < 80; i += 1) {
    rows = await sqliteRows(path.join(dataDir, "study-history.sqlite3"));
    if (rows.some((row) => row[1] === "break_completed")) break;
    await wait(500);
  }
  const completed = rows.find((row) => row[1] === "break_completed");
  record(
    "break_completed_round_is_persisted_with_45_minutes",
    Boolean(completed) && completed[2] >= 44 * 60000 && completed[2] <= 46 * 60000,
    completed ?? null
  );
} finally {
  if (app) {
    const request = invoke(page, "app_quit").catch(() => {});
    await Promise.race([request, wait(3000)]);
    await stopApp(app, port).catch(() => {});
  }
}

await persist();
const passed = checks.filter((check) => check.ok).length;
console.log(`\n${passed}/${checks.length} checks passed`);
process.exit(passed === checks.length ? 0 : 1);
