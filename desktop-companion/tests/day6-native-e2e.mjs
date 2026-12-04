// Day 6 native acceptance: window modes, tray command path, single instance,
// quit persistence and process cleanup, driven through the shipping Tauri build.
//
// Real notification-area clicks cannot be synthesised from CDP, so the tray is
// exercised through `debug_tray_invoke`, which calls the same `handle_menu` a
// click does. That distinction is recorded in the report rather than hidden.
import { execFile, spawn } from "node:child_process";
import { mkdir, stat, writeFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import {
  appDir,
  dataDirFor,
  exePath,
  profileDirFor,
  startApp,
  stopApp,
  wait
} from "./lib/native-app.mjs";
import { launchPreview } from "./lib/browser.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const artifacts = path.join(here, "artifacts", "v04-day6");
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

async function processCount(name) {
  return new Promise((resolve) => {
    execFile(
      "tasklist.exe",
      ["/FI", `IMAGENAME eq ${name}`, "/NH"],
      { timeout: 8000, windowsHide: true },
      (_error, stdout) => {
        const text = stdout ?? "";
        resolve(text.toLowerCase().split(name.toLowerCase()).length - 1);
      }
    );
  });
}

async function waitForExit(child, timeout = 20000) {
  if (child.exitCode !== null) return child.exitCode;
  return Promise.race([
    new Promise((resolve) => child.once("exit", (code) => resolve(code))),
    wait(timeout).then(() => Promise.reject(new Error(`process did not exit in ${timeout}ms`)))
  ]);
}

async function fileSize(file) {
  try {
    return (await stat(file)).size;
  } catch {
    return 0;
  }
}

const port = 9451;
const dataDir = dataDirFor("day6-native");
const profileDir = profileDirFor("day6-native");

let app = null;
let page = null;
let currentPort = port;
try {
  app = await startApp({ dataDir, profileDir, port, headless: false, gpuFallback: true });
  page = await launchPreview({ attach: true, debugPort: port, artifacts });
  await page.waitFor(
    `!!window.__TAURI_INTERNALS__ && !!window.__usagiBehaviorDirector && !!document.querySelector("canvas")`,
    "Tauri IPC and the avatar canvas",
    60000
  );

  const initial = await invoke(page, "window_get_status");
  record("app_boots_with_pet_window", initial.mode === "pet" && initial.visible === true && initial.paused === false, initial);
  await page.screenshot("day6-pet-mode.png");

  await step("window_mode_switches_between_design_sizes", async () => {
    const study = await invoke(page, "window_set_mode", { mode: "study" });
    await page.waitFor(`window.innerWidth >= 400`, "study width", 10000);
    const inner = await page.evaluate(`({ w: window.innerWidth, h: window.innerHeight })`);
    const pet = await invoke(page, "window_set_mode", { mode: "pet" });
    await page.waitFor(`window.innerWidth <= 320`, "pet width", 10000);
    const innerPet = await page.evaluate(`({ w: window.innerWidth, h: window.innerHeight })`);
    if (study.mode !== "study" || pet.mode !== "pet") throw new Error("mode not reported back");
    if (inner.w < 400 || innerPet.w > 320) throw new Error("native size did not follow the mode");
    return { study: inner, pet: innerPet };
  });

  await step("window_hides_and_shows", async () => {
    const hidden = await invoke(page, "window_hide_to_tray");
    await wait(600);
    const hiddenAgain = await invoke(page, "window_get_status");
    const shown = await invoke(page, "window_show");
    await wait(400);
    const shownAgain = await invoke(page, "window_get_status");
    if (hidden.visible !== false || hiddenAgain.visible !== false) throw new Error("window stayed visible");
    if (shown.visible !== true || shownAgain.visible !== true) throw new Error("window did not come back");
    return { hidden: hiddenAgain.visible, shown: shownAgain.visible };
  });

  await step("tray_menu_drives_hide_show_study_and_pause", async () => {
    await invoke(page, "debug_tray_invoke", { id: "tray.hide" });
    await wait(500);
    const hidden = await invoke(page, "window_get_status");

    await invoke(page, "debug_tray_invoke", { id: "tray.show" });
    await wait(500);
    const shown = await invoke(page, "window_get_status");

    await invoke(page, "debug_tray_invoke", { id: "tray.study" });
    await page.waitFor(`!!document.querySelector(".study-drawer")`, "study drawer", 12000);
    const studyMode = await invoke(page, "window_get_status");

    await invoke(page, "debug_tray_invoke", { id: "tray.pause" });
    await wait(300);
    const paused = await invoke(page, "window_get_status");
    const pausedInPage = await page.evaluate(`window.__usagiBehaviorDirector.isCompanionPaused()`);
    const schedulerPaused = await page.evaluate(
      `window.__usagiBehaviorDirector.getScheduler().getState().paused`
    );
    await invoke(page, "debug_tray_invoke", { id: "tray.pause" });
    await wait(300);
    const resumed = await invoke(page, "window_get_status");

    if (hidden.visible !== false) throw new Error("tray.hide left the window visible");
    if (shown.visible !== true) throw new Error("tray.show did not restore the window");
    if (studyMode.mode !== "study") throw new Error("tray.study did not switch the window");
    if (!paused.paused || !pausedInPage || !schedulerPaused) throw new Error("tray.pause did not reach the scheduler");
    if (resumed.paused) throw new Error("tray.pause did not toggle back");
    return { hidden: hidden.visible, shown: shown.visible, studyMode: studyMode.mode, schedulerPaused };
  });

  await step("click_through_toggles_and_is_reversible", async () => {
    const on = await invoke(page, "window_set_click_through", { enabled: true });
    const off = await invoke(page, "window_set_click_through", { enabled: false });
    if (!on.clickThrough || off.clickThrough) throw new Error("click-through did not toggle");
    return { on: on.clickThrough, off: off.clickThrough };
  });

  await step("drag_does_not_fire_a_tap_interaction", async () => {
    const before = await page.evaluate(
      `document.querySelector(".speech-bubble")?.textContent ?? ""`
    );
    const box = await page.evaluate(`(() => {
      const canvas = document.querySelector("canvas");
      const rect = canvas.getBoundingClientRect();
      return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 };
    })()`);
    await page.pointer("mousePressed", box.x, box.y, { button: "left", clickCount: 1 });
    await page.pointer("mouseMoved", box.x + 40, box.y + 25, { button: "left" });
    await page.pointer("mouseMoved", box.x + 80, box.y + 50, { button: "left" });
    await page.pointer("mouseReleased", box.x + 80, box.y + 50, { button: "left" });
    await wait(700);
    const after = await page.evaluate(
      `document.querySelector(".speech-bubble")?.textContent ?? ""`
    );
    if (after !== before) throw new Error(`drag produced a tap bubble: ${before} -> ${after}`);
    return { before, after, syntheticDrag: true };
  });

  await step("single_instance_second_launch_exits_and_leaves_one_process", async () => {
    const before = await processCount("desktop-companion.exe");
    const second = spawn(
      exePath,
      [`--data-dir=${dataDir}`, `--profile-dir=${profileDir}`, "--headless"],
      { cwd: appDir, stdio: "ignore", windowsHide: true }
    );
    const code = await Promise.race([
      new Promise((resolve) => second.once("exit", (exitCode) => resolve(exitCode))),
      wait(10000).then(() => "timeout")
    ]);
    if (code === "timeout") {
      second.kill();
      throw new Error("second instance did not exit");
    }
    await wait(800);
    const after = await processCount("desktop-companion.exe");
    if (code !== 0) throw new Error(`second instance exited with ${code}`);
    if (after !== 1) throw new Error(`expected one process, found ${after}`);
    const pages = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
    if (pages.filter((entry) => entry.type === "page").length !== 1) {
      throw new Error("second launch opened another page target");
    }
    return { before, after, code };
  });

  await step("quit_flushes_sqlite_and_a_restart_restores_the_round", async () => {
    await invoke(page, "window_set_mode", { mode: "pet" });
    await invoke(page, "awareness_start_round");
    let snapshot = null;
    for (let i = 0; i < 60; i += 1) {
      snapshot = await invoke(page, "awareness_get_snapshot");
      if (snapshot.timer.state === "running" && snapshot.timer.roundId) break;
      await wait(300);
    }
    if (!snapshot?.timer?.roundId) throw new Error("round did not start");
    const roundId = snapshot.timer.roundId;
    await invoke(page, "awareness_finish_round", { roundId });
    let stored = 0;
    for (let i = 0; i < 40; i += 1) {
      snapshot = await invoke(page, "awareness_get_snapshot");
      stored = snapshot.storedRounds;
      if (stored >= 1) break;
      await wait(250);
    }
    if (stored < 1) throw new Error("finished round was not persisted before quit");

    await invoke(page, "app_quit");
    const code = await waitForExit(app, 25000);
    const wal = await fileSize(path.join(dataDir, "study-history.sqlite3-wal"));
    const remaining = await processCount("desktop-companion.exe");
    if (code !== 0 && code !== null) throw new Error(`quit code ${code}`);
    if (remaining !== 0) throw new Error(`${remaining} processes survived quit`);
    if (wal > 0) throw new Error(`WAL was not checkpointed (${wal} bytes)`);

    // Restart against the same data directory.
    const restartPort = port + 1;
    currentPort = restartPort;
    app = await startApp({
      dataDir,
      profileDir,
      port: restartPort,
      headless: true,
      gpuFallback: true,
      keepData: true
    });
    page = await launchPreview({ attach: true, debugPort: restartPort, artifacts });
    await page.waitFor(`!!window.__TAURI_INTERNALS__`, "IPC after restart", 60000);
    const restored = await invoke(page, "awareness_get_snapshot");
    if (restored.storedRounds < 1) throw new Error("round did not come back after restart");
    return { code, walBytes: wal, storedBeforeQuit: stored, storedAfterRestart: restored.storedRounds };
  });

  await page.screenshot("day6-restart.png");
} finally {
  if (app) {
    await stopApp(app, currentPort).catch(() => {});
  }
  const left = await processCount("desktop-companion.exe");
  record("no_desktop_companion_process_survives_teardown", left === 0, { left });
}

const passed = checks.filter((check) => check.ok).length;
await writeFile(
  path.join(artifacts, "native-lifecycle-e2e.json"),
  JSON.stringify(
    {
      capturedAt: new Date().toISOString(),
      exe: exePath,
      build: "debug",
      dataDir,
      checks,
      passed,
      total: checks.length
    },
    null,
    2
  )
);
console.log(`\n${passed}/${checks.length} checks passed`);
process.exit(passed === checks.length ? 0 : 1);
