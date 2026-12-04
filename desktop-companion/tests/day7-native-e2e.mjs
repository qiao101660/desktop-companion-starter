// Day 7.1: real Windows desktop acceptance.
//
// Runs the shipping Tauri debug build on the real desktop, drives the same IPC
// the UI uses, and adds checks the Day 6 script did not have: physical window
// geometry at two DPI scales, cross-monitor placement, persisted position after
// a real restart, Win32 `WM_NCHITTEST` probing for the per-pixel hit mask, and
// a real mouse drag through `SendInput`.
//
// Synthetic desktop input is still desktop input: the OS, the window manager
// and the WebView all see it. Tray clicks are the one thing that cannot be
// synthesised reliably, so they stay a separate manual item.
import { execFile, spawn } from "node:child_process";
import { mkdir, readFile, stat, writeFile } from "node:fs/promises";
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

function powershell(script, args) {
  return new Promise((resolve, reject) => {
    execFile(
      "powershell.exe",
      ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path.join(artifacts, script), ...args],
      { timeout: 30000, windowsHide: true },
      (error, stdout, stderr) => {
        if (error) {
          reject(new Error(`${script}: ${stderr || error.message}`));
          return;
        }
        try {
          resolve(JSON.parse(stdout.trim()));
        } catch {
          resolve({ raw: stdout.trim() });
        }
      }
    );
  });
}

async function hitTest(x, y) {
  const result = await powershell("hit-test.ps1", [
    "-ProcessId",
    String(app.pid),
    "-X",
    String(Math.round(x)),
    "-Y",
    String(Math.round(y))
  ]);
  return result.result;
}

async function captureDesktop(name, metrics, margin = 40) {
  const x = Math.max(0, metrics.x - margin);
  const y = Math.max(0, metrics.y - margin);
  const width = Math.min(1920 - x, metrics.width + margin * 2);
  const height = Math.min(1080 - y, metrics.height + margin * 2);
  const out = path.join(artifacts, name);
  return powershell("capture-region.ps1", [
    "-X",
    String(x),
    "-Y",
    String(y),
    "-Width",
    String(width),
    "-Height",
    String(height),
    "-OutFile",
    out
  ]);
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

async function waitForExit(child, timeout = 25000) {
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

async function metrics(page) {
  return invoke(page, "debug_window_metrics");
}

async function quitApp() {
  const request = invoke(page, "app_quit").catch(() => {});
  await Promise.race([request, wait(3000)]);
}

const port = 9461;
const dataDir = dataDirFor("day7-native");
const profileDir = profileDirFor("day7-native");

let app = null;
let page = null;
let currentPort = port;
const pageInfo = {};

try {
  app = await startApp({ dataDir, profileDir, port, headless: false, gpuFallback: true });
  page = await launchPreview({ attach: true, debugPort: port, artifacts });
  await page.waitFor(
    `!!window.__TAURI_INTERNALS__ && !!document.querySelector("canvas") && window.innerWidth > 100`,
    "Tauri IPC and the avatar canvas",
    60000
  );

  const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  const target = targets.find((entry) => entry.type === "page");
  const version = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
  pageInfo.url = target?.url ?? "";
  pageInfo.title = target?.title ?? "";
  pageInfo.browser = version.Browser ?? "";

  const initial = await invoke(page, "window_get_status");
  record(
    "app_boots_pet_mode_and_loads_a_real_page",
    initial.mode === "pet" &&
      initial.visible === true &&
      pageInfo.url !== "" &&
      !pageInfo.url.startsWith("about:blank") &&
      pageInfo.url.includes("127.0.0.1:1420"),
    { ...pageInfo, status: initial }
  );

  const petMetrics = await metrics(page);
  record(
    "pet_window_is_200x324_logical_at_125pct",
    petMetrics.width === 250 && petMetrics.height === 405 && petMetrics.scaleFactor === 1.25,
    petMetrics
  );
  await page.screenshot("day7-pet-cdp.png");
  await captureDesktop("day7-pet-desktop.png", petMetrics);

  await step("study_mode_and_back_use_real_physical_sizes", async () => {
    const study = await invoke(page, "window_set_mode", { mode: "study" });
    await page.waitFor(`window.innerWidth >= 400`, "study width", 10000);
    const studyMetrics = await metrics(page);
    await page.screenshot("day7-study-cdp.png");
    await captureDesktop("day7-study-desktop.png", studyMetrics);
    const pet = await invoke(page, "window_set_mode", { mode: "pet" });
    await page.waitFor(`window.innerWidth <= 320`, "pet width", 10000);
    const back = await metrics(page);
    if (study.mode !== "study" || pet.mode !== "pet") throw new Error("mode was not reported back");
    if (studyMetrics.width !== 525 || studyMetrics.height !== 850)
      throw new Error(`study physical size ${studyMetrics.width}x${studyMetrics.height}`);
    if (back.width !== 250 || back.height !== 405)
      throw new Error(`pet physical size ${back.width}x${back.height}`);
    return { study: studyMetrics, pet: back };
  });

  await step("always_on_top_toggles", async () => {
    const off = await invoke(page, "window_set_always_on_top", { enabled: false });
    const on = await invoke(page, "window_set_always_on_top", { enabled: true });
    if (off.alwaysOnTop || !on.alwaysOnTop) throw new Error("always-on-top did not toggle");
    return { off: off.alwaysOnTop, on: on.alwaysOnTop };
  });

  await step("cross_monitor_move_switches_dpi_and_keeps_logical_size", async () => {
    // DISPLAY5 is 2560x1440 at 96 DPI; DISPLAY1 is 1920x1080 at 120 DPI.
    await invoke(page, "debug_window_set_position", { x: 2100, y: 120 });
    await wait(1200);
    const secondaryPet = await metrics(page);
    if (secondaryPet.scaleFactor !== 1.0) throw new Error(`secondary scale ${secondaryPet.scaleFactor}`);
    if (secondaryPet.width !== 200 || secondaryPet.height !== 324)
      throw new Error(`secondary pet size ${secondaryPet.width}x${secondaryPet.height}`);

    await invoke(page, "window_set_mode", { mode: "study" });
    await wait(800);
    const secondaryStudy = await metrics(page);
    if (secondaryStudy.width !== 420 || secondaryStudy.height !== 680)
      throw new Error(`secondary study size ${secondaryStudy.width}x${secondaryStudy.height}`);
    await invoke(page, "window_set_mode", { mode: "pet" });
    await wait(800);

    await invoke(page, "debug_window_set_position", { x: 240, y: 140 });
    await wait(1200);
    const primary = await metrics(page);
    if (primary.scaleFactor !== 1.25) throw new Error(`primary scale ${primary.scaleFactor}`);
    if (primary.width !== 250 || primary.height !== 405)
      throw new Error(`primary pet size ${primary.width}x${primary.height}`);
    return { secondaryPet, secondaryStudy, primary };
  });

  await step("per_pixel_hit_test_routes_transparent_pixels_to_the_desktop", async () => {
    await invoke(page, "window_set_mode", { mode: "pet" });
    await invoke(page, "debug_window_set_position", { x: 300, y: 180 });
    await wait(900);
    const box = await metrics(page);
    const enabled = await invoke(page, "window_set_pixel_click_through", { enabled: true });
    if (!enabled.pixelClickThrough) throw new Error("pixel click-through did not enable");

    let ready = false;
    for (let i = 0; i < 50; i += 1) {
      const status = await invoke(page, "window_get_status");
      if (status.hitMaskReady) {
        ready = true;
        break;
      }
      await wait(200);
    }
    if (!ready) throw new Error("no alpha mask arrived from the renderer");

    const maskDebug = await page.evaluate(`window.__usagiHitMaskDebug ?? null`);
    console.log("MASK_DEBUG", JSON.stringify(maskDebug));
    const corner = await hitTest(box.x + 4, box.y + 4);
    const leftMiddle = await hitTest(box.x + 4, box.y + box.height / 2);
    const topbar = await hitTest(box.x + box.width / 2, box.y + 12);
    const belly = await hitTest(box.x + box.width / 2, box.y + box.height * 0.55);
    await captureDesktop("day7-pixel-hit-desktop.png", box);

    await invoke(page, "window_set_pixel_click_through", { enabled: false });
    await wait(300);
    const cornerOff = await hitTest(box.x + 4, box.y + 4);

    const exclusive = await invoke(page, "window_set_pixel_click_through", { enabled: true });
    const whole = await invoke(page, "window_set_click_through", { enabled: true });
    await invoke(page, "window_set_click_through", { enabled: false });

    if (corner !== -1) throw new Error(`corner hit=${corner}, expected HTTRANSPARENT`);
    if (leftMiddle !== -1) throw new Error(`left edge hit=${leftMiddle}, expected HTTRANSPARENT`);
    if (topbar !== 1) throw new Error(`topbar hit=${topbar}, expected HTCLIENT`);
    if (belly !== 1) throw new Error(`belly hit=${belly}, expected HTCLIENT`);
    if (cornerOff !== 1) throw new Error(`disabled corner hit=${cornerOff}, expected HTCLIENT`);
    if (whole.pixelClickThrough) throw new Error("whole-window mode did not disable pixel mode");
    return {
      corner,
      leftMiddle,
      topbar,
      belly,
      cornerOff,
      maskDebug,
      maskReady: exclusive.hitMaskReady
    };
  });

  await step("a_real_mouse_drag_moves_the_window_without_a_pet_tap", async () => {
    // Let the activation click's bubble expire so the comparison measures the
    // drag alone.
    await wait(3000);
    const before = await metrics(page);
    const centerX = before.x + before.width / 2;
    const centerY = before.y + before.height * 0.55;
    const activation = await powershell("drag.ps1", [
      "-FromX",
      String(Math.round(centerX)),
      "-FromY",
      String(Math.round(centerY)),
      "-ToX",
      String(Math.round(centerX)),
      "-ToY",
      String(Math.round(centerY)),
      "-ActivateOnly"
    ]);
    await wait(400);
    const beforeDrag = await metrics(page);
    console.log("DRAG_POSITIONS", JSON.stringify({ before, beforeDrag }));
    const tapsBefore = await page.evaluate(`window.__usagiTapCount ?? 0`);
    const dragResult = await powershell("drag.ps1", [
      "-FromX",
      String(Math.round(centerX)),
      "-FromY",
      String(Math.round(centerY)),
      "-ToX",
      String(Math.round(centerX + 70)),
      "-ToY",
      String(Math.round(centerY + 45)),
      "-SkipActivate"
    ]);
    console.log("DRAG_RESULT", JSON.stringify({ activation, dragResult }));
    await wait(1200);
    const after = await metrics(page);
    const tapsAfter = await page.evaluate(`window.__usagiTapCount ?? 0`);
    const dx = after.x - beforeDrag.x;
    const dy = after.y - beforeDrag.y;
    // The OS drag starts only after the interaction layer's 18 px threshold, so
    // the window travels roughly 70% of the pointer path. What matters is that
    // real input moved it in the right direction and that no tap fired.
    if (dx < 25 || dx > 90 || dy < 15 || dy > 60)
      throw new Error(`window moved ${dx},${dy}, expected a forward drag`);
    if (tapsAfter !== tapsBefore)
      throw new Error(`drag produced a tap: ${tapsBefore} -> ${tapsAfter}`);
    return { before, beforeDrag, after, dx, dy, tapsBefore, tapsAfter };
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
    return { before, after, code };
  });

  const quitPosition = { x: 400, y: 200 };
  await step("quit_exits_cleanly_and_checkpoints_sqlite", async () => {
    await invoke(page, "window_set_mode", { mode: "pet" });
    await invoke(page, "debug_window_set_position", quitPosition);
    await wait(700);
    await quitApp();
    const code = await waitForExit(app);
    const wal = await fileSize(path.join(dataDir, "study-history.sqlite3-wal"));
    const remaining = await processCount("desktop-companion.exe");
    if (code !== 0 && code !== null) throw new Error(`quit code ${code}`);
    if (remaining !== 0) throw new Error(`${remaining} processes survived quit`);
    if (wal > 0) throw new Error(`WAL was not checkpointed (${wal} bytes)`);
    return { code, walBytes: wal, remaining };
  });

  currentPort = port + 1;
  app = await startApp({
    dataDir,
    profileDir,
    port: currentPort,
    headless: false,
    gpuFallback: true,
    keepData: true
  });
  page = await launchPreview({ attach: true, debugPort: currentPort, artifacts });
  await page.waitFor(`!!window.__TAURI_INTERNALS__ && !!document.querySelector("canvas")`, "IPC after restart", 60000);

  await step("window_position_is_restored_after_restart", async () => {
    const restored = await metrics(page);
    if (restored.x !== quitPosition.x || restored.y !== quitPosition.y)
      throw new Error(`restored at ${restored.x},${restored.y}`);
    await page.screenshot("day7-restart-cdp.png");
    return restored;
  });

  await step("an_offscreen_position_is_clamped_on_the_next_launch", async () => {
    await invoke(page, "debug_window_set_position", { x: -4000, y: -2500 });
    await wait(500);
    await quitApp();
    await waitForExit(app);

    currentPort = port + 2;
    app = await startApp({
      dataDir,
      profileDir,
      port: currentPort,
      headless: false,
      gpuFallback: true,
      keepData: true
    });
    page = await launchPreview({ attach: true, debugPort: currentPort, artifacts });
    await page.waitFor(`!!window.__TAURI_INTERNALS__`, "IPC after clamp restart", 60000);
    const clamped = await metrics(page);
    if (clamped.x < 0 || clamped.y < 0) throw new Error(`still offscreen at ${clamped.x},${clamped.y}`);
    if (clamped.x + clamped.width > 1920 || clamped.y + clamped.height > 1020)
      throw new Error(`outside the primary work area: ${JSON.stringify(clamped)}`);
    return clamped;
  });

  await quitApp();
  await waitForExit(app);
  await stopApp(app, currentPort);
  app = null;
} finally {
  if (app) {
    await stopApp(app, currentPort).catch(() => {});
  }
  const left = await processCount("desktop-companion.exe");
  record("no_desktop_companion_process_survives_teardown", left === 0, { left });
}

const passed = checks.filter((check) => check.ok).length;
await writeFile(
  path.join(artifacts, "day7-native-e2e.json"),
  JSON.stringify(
    {
      capturedAt: new Date().toISOString(),
      exe: exePath,
      build: "debug",
      page: pageInfo,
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
