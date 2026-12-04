// Day 7.2: the production foreground path against a real VS Code window.
//
// Every other native suite pins the scene with `--force-scene=study`, because
// the CDP driver owns the foreground. This run does not: it brings a real
// `Code.exe` window to the front with the acceptance `focus_window` helper,
// starts the shipping app without the override, and waits for the real sampler
// + classifier to report vscode -> stable_study -> a running round.
//
// If VS Code is already running the existing window is used and left alone;
// only a window this script started is closed at the end.
import { execFile } from "node:child_process";
import { spawn } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { launchPreview, wait } from "./lib/browser.mjs";
import {
  dataDirFor,
  profileDirFor,
  startApp,
  stopApp
} from "./lib/native-app.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const artifacts = path.join(here, "artifacts", "v04-day7");
await mkdir(artifacts, { recursive: true });

const checks = [];
const timeline = [];
function record(name, ok, detail = null) {
  checks.push({ name, ok, detail });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` ${JSON.stringify(detail)}` : ""}`);
}
function mark(label, extra = {}) {
  timeline.push({ at: new Date().toISOString(), label, ...extra });
}

function exec(command, args, timeout = 20000) {
  return new Promise((resolve, reject) => {
    execFile(command, args, { timeout, windowsHide: true }, (error, stdout, stderr) => {
      if (error) reject(new Error(`${command}: ${stderr || error.message}`));
      else resolve(stdout);
    });
  });
}

function ps(script) {
  return exec("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", script]);
}

const codeExe = path.join(
  process.env.LOCALAPPDATA ?? "C:\\Users\\dell\\AppData\\Local",
  "Programs",
  "Microsoft VS Code",
  "Code.exe"
);
const focusWindow = path.join(here, "..", "src-tauri", "target", "debug", "focus_window.exe");
const port = 9482;
const dataDir = dataDirFor("day7-vscode");
const profileDir = profileDirFor("day7-vscode");

let app = null;
let page = null;
let focus = null;
let codeWindowPid = null;
let startedCode = false;

const invoke = (cmd, args = {}) =>
  page.evaluate(
    `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)})`
  );

try {
  const findWindowPid =
    "$p = @(Get-Process Code -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 -and $_.MainWindowTitle -like '*Visual Studio Code*' }); if ($p.Count -gt 0) { $p[0].Id }";
  const existing = (await ps(findWindowPid)).trim();
  if (existing) {
    codeWindowPid = Number(existing);
  } else {
    const folder = path.join(process.env.TEMP ?? ".", "usagi-vscode-day7");
    await mkdir(folder, { recursive: true });
    spawn(codeExe, [folder], { stdio: "ignore", windowsHide: false, detached: false });
    startedCode = true;
    // VS Code publishes a splash/launcher window first and replaces it a few
    // seconds later; focusing that one loses the foreground when it closes.
    await wait(12000);
    const deadline = Date.now() + 45000;
    while (Date.now() < deadline) {
      await wait(1000);
      const pid = (await ps(findWindowPid)).trim();
      if (pid) {
        codeWindowPid = Number(pid);
        break;
      }
    }
  }
  record("real_vscode_window_is_available", Boolean(codeWindowPid), { pid: codeWindowPid, startedCode });
  if (!codeWindowPid) throw new Error("VS Code window did not appear");

  app = await startApp({
    dataDir,
    profileDir,
    port,
    headless: true,
    gpuFallback: false,
    forceScene: false,
    timeout: 90000
  });
  page = await launchPreview({ attach: true, debugPort: port, artifacts });
  await page.waitFor(`!!window.__TAURI_INTERNALS__`, "IPC", 60000);
  mark("app_ready_without_force_scene");

  // Focus only after the app is up: anything that runs during startup (the
  // cleanup helpers in startApp) may briefly take the foreground, and the
  // classifier must see a clean, uninterrupted VS Code stretch.
  focus = spawn(focusWindow, ["--pid", String(codeWindowPid), "--sample", "--settle", "1200", "--hold", "90000"], {
    stdio: ["ignore", "pipe", "ignore"],
    windowsHide: true
  });
  const focusResult = await new Promise((resolve, reject) => {
    let buffer = "";
    const timer = setTimeout(() => reject(new Error("focus_window produced no output")), 15000);
    focus.stdout.on("data", (chunk) => {
      buffer += chunk.toString();
      const line = buffer.split(/\r?\n/).find((entry) => entry.trim().startsWith("{"));
      if (line) {
        clearTimeout(timer);
        try {
          resolve(JSON.parse(line));
        } catch (error) {
          reject(error);
        }
      }
    });
    focus.on("exit", () => reject(new Error("focus_window exited early")));
  });
  mark("vscode_focused");
  record("focus_helper_holds_a_real_vscode_foreground", focusResult.focused === true && focusResult.stillForeground === true, focusResult);

  let last = null;
  let stableAt = null;
  const deadline = Date.now() + 45000;
  while (Date.now() < deadline) {
    last = await invoke("awareness_get_snapshot");
    if (
      last.scene.scene === "study" &&
      last.scene.studyApp === "vscode" &&
      last.scene.stability === "stable_study"
    ) {
      if (!stableAt) stableAt = Date.now();
      if (last.timer.state === "running") break;
    }
    await wait(500);
  }
  mark("classified", {
    scene: last?.scene,
    timerState: last?.timer?.state,
    roundId: last?.timer?.roundId
  });
  const foregroundProbe = path.join(artifacts, "probe-foreground.ps1");
  const foreground = (
    await ps(`& '${foregroundProbe}' -Seconds 1`)
  ).trim();
  mark("foreground_checked", { foreground });
  record("foreground_stayed_on_vscode", /\bCode\b/.test(foreground) && /Visual Studio Code/.test(foreground), {
    foreground
  });

  record(
    "real_vscode_foreground_classified_as_study",
    last?.scene?.scene === "study" && last?.scene?.studyApp === "vscode",
    last?.scene ?? null
  );
  record(
    "classifier_reached_stable_study",
    last?.scene?.stability === "stable_study",
    { stability: last?.scene?.stability, stableMs: stableAt ? Date.now() - stableAt : null }
  );
  record(
    "stable_study_auto_started_a_round",
    last?.timer?.state === "running" && Boolean(last?.timer?.roundId),
    { state: last?.timer?.state, roundId: last?.timer?.roundId }
  );

  await writeFile(
    path.join(artifacts, "day7-vscode-foreground.json"),
    JSON.stringify(
      { capturedAt: new Date().toISOString(), codeWindowPid, startedCode, checks, timeline },
      null,
      2
    )
  );
} finally {
  if (app) {
    await invoke("app_quit").catch(() => {});
    await wait(1500);
    await stopApp(app, port).catch(() => {});
  }
  if (focus) focus.kill();
  if (startedCode) {
    await ps(
      "Get-Process Code -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | ForEach-Object { try { $_.CloseMainWindow() | Out-Null } catch {} }"
    ).catch(() => {});
  }
}

const passed = checks.filter((check) => check.ok).length;
console.log(`\n${passed}/${checks.length} checks passed`);
process.exit(passed === checks.length ? 0 : 1);
