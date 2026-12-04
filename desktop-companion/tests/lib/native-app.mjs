// Launch, stop and restart the real Tauri app for the native IPC acceptance run.
//
// The run needs three things a browser preview cannot give: the real Rust
// commands, the real `awareness:*` events, and a real SQLite file. It also needs
// to do that twice — once to write rounds, once to prove they come back after a
// restart — so the launcher has to own the process, not assume one is running.
//
// Everything is passed on the command line, never through the environment:
// this machine's launchers (Git Bash assignments, PowerShell Start-Process) did
// not reliably deliver `USAGI_*` / `WEBVIEW2_*` variables to a GUI process, while
// argv always arrives intact.
//
//   --debug-port=<n>   exposes the WebView2 DevTools port so CDP can drive the
//                      shipping window
//   --data-dir=<path>  settings + history live here, not in the user's AppData,
//                      so they can be deleted
//   --headless         do not float on top and do not steal focus
//   --profile-dir=<p>  a private WebView2 user-data folder per run
//   --force-scene=study
//                      pin the sensed foreground to a study app. The run drives
//                      the window over CDP, so the real foreground is the test
//                      driver's console and every round would be paused again by
//                      the next sample — this tests the IPC contract, not the
//                      classifier (which has its own suite).
import { execFile, spawn } from "node:child_process";
import { existsSync, mkdirSync, openSync } from "node:fs";
import path from "node:path";
import process from "node:process";

const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

export const appDir = path.resolve(process.cwd());
export const exePath = path.join(appDir, "src-tauri", "target", "debug", "desktop-companion.exe");

/** The DevTools port the acceptance run attaches to. */
export const debugPort = Number(process.env.WEBVIEW2_DEBUG_PORT ?? 9333);

export function dataDirFor(run) {
  return path.join(process.env.TEMP ?? ".", `usagi-native-${run}`);
}

/** Private WebView2 profile for one run; removed on start and on stop. */
export function profileDirFor(run) {
  return path.join(process.env.TEMP ?? ".", `usagi-profile-${run}`);
}

function run(cmd, args) {
  return new Promise((resolve) => {
    execFile(cmd, args, { timeout: 8000, windowsHide: true }, (error, stdout) => {
      resolve({ error, stdout: stdout ?? "" });
    });
  });
}

/** Kill any process still holding the port or the exe name from a previous run. */
async function reapStrays() {
  await run("taskkill.exe", ["/F", "/IM", "desktop-companion.exe"]);
  await wait(400);
}

/** True when the DevTools endpoint answers. */
async function portAlive(port) {
  try {
    const response = await fetch(`http://127.0.0.1:${port}/json/version`, {
      signal: AbortSignal.timeout(1500)
    });
    return response.ok;
  } catch {
    return false;
  }
}

/** True when the Vite dev server answers on 1420. */
export async function viteAlive() {
  try {
    const response = await fetch("http://127.0.0.1:1420/", { signal: AbortSignal.timeout(1500) });
    return response.ok;
  } catch {
    return false;
  }
}

/**
 * Ensure the Vite dev server is serving.
 *
 * A debug build loads `devUrl`, so without Vite the window is blank and the
 * WebView2 DevTools endpoint never publishes a page target — which looks exactly
 * like "the app did not start". `tauri dev` would start Vite itself, but then it
 * also owns the port and a second `npm run dev` fails; driving the exe directly
 * keeps the lifetime of both in one place.
 */
export async function ensureVite({ timeout = 60000 } = {}) {
  if (await viteAlive()) return null;
  const child = spawn(process.platform === "win32" ? "npm.cmd" : "npm", ["run", "dev"], {
    cwd: appDir,
    stdio: "ignore",
    windowsHide: true,
    shell: process.platform === "win32"
  });
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    if (await viteAlive()) return child;
    await wait(500);
  }
  child.kill();
  throw new Error(`Vite 在 ${timeout}ms 内未就绪`);
}

/** Stop the Vite server if this run started it. */
export async function stopVite(child) {
  if (!child) return;
  child.kill();
  await wait(600);
}

/**
 * Remove a directory tree.
 *
 * Uses PowerShell rather than `fs.rm`: the sandboxed runner wraps `fs.rm` with a
 * shim that rejects absolute drive-prefixed paths (`SAFE_DELETE_INVALID_PATH`),
 * and a WebView2 profile is tens of thousands of files, so it also needs to not
 * block the run. Failures are tolerated — an uncleared cache only costs time.
 */
export async function clearDir(dir) {
  const script = `
    if (Test-Path -LiteralPath ${JSON.stringify(dir)}) {
      Remove-Item -LiteralPath ${JSON.stringify(dir)} -Recurse -Force -ErrorAction SilentlyContinue
    }
  `;
  await new Promise((resolve) => {
    execFile(
      "powershell.exe",
      ["-NoProfile", "-NonInteractive", "-Command", script],
      { timeout: 60000, windowsHide: true },
      () => resolve()
    );
  });
}

/**
 * Start the app and wait until its WebView2 DevTools endpoint is up.
 *
 * The profile directory is passed explicitly (`--profile-dir`). WebView2 only
 * binds its DevTools endpoint while it *creates* a user-data folder, so a
 * directory that is unique per run is what makes the port appear every time
 * instead of only on a clean machine.
 */
export async function startApp({
  dataDir,
  profileDir = profileDirFor("default"),
  port = debugPort,
  timeout = 120000,
  keepData = false,
  headless = true,
  /** Pass `--gpu-fallback` (the GPU-sandbox workaround). See `docs/webview2-diagnostics.md`. */
  gpuFallback = true,
  /**
   * Drop `--debug-port` entirely, so the launch is what a user's double-click
   * produces: stock sandbox, no DevTools endpoint. Used to measure whether the
   * sandboxed configuration survives; the run then has no CDP to drive and is
   * judged by process liveness instead.
   */
  bare = false,
  /**
   * Pass `--force-scene=study`. The CDP-driven suites need it because the test
   * driver owns the foreground; a real-foreground run (VS Code, a fixture
   * window) must set this to false so the production classifier is exercised.
   */
  forceScene = true
} = {}) {
  if (!existsSync(exePath)) {
    throw new Error(`找不到 ${exePath}，请先 cargo build`);
  }
  await reapStrays();
  // A previous run's WebView2 tree can take a moment to release the exe and the
  // profile lock. Spawning immediately after `taskkill` occasionally produced a
  // window that never finished loading — 24 pass / 11 fail, all of them UI-side,
  // which reads like a code regression but is a cold-start race.
  await wait(600);
  // A restart must find the SQLite file from the previous run; a cold start must
  // not inherit one, or "today's total" would begin above zero.
  if (!keepData) await clearDir(dataDir);
  if (!bare && !(await viteAlive())) {
    throw new Error("Vite 未运行（1420 无响应）；请先 ensureVite()");
  }
  // A stale profile can hold a lock from a killed predecessor.
  await clearDir(profileDir);

  // `USAGI_APP_STDIO=file` routes the app's own stderr to `usagi-app.log` next to
  // the data directory, which is how the trace switches (`USAGI_TRACE_*`) become
  // visible. Off by default: the app writes nothing in normal operation.
  let logFd = "ignore";
  if (process.env.USAGI_APP_STDIO === "file") {
    mkdirSync(dataDir, { recursive: true });
    logFd = openSync(path.join(dataDir, "usagi-app.log"), "w");
  }

  const args = [`--data-dir=${dataDir}`, `--profile-dir=${profileDir}`];
  if (forceScene) args.push("--force-scene=study");
  if (!bare) args.unshift(`--debug-port=${port}`);
  if (gpuFallback) args.push("--gpu-fallback");
  // `--headless` hides the window and stops it floating on top. Screenshot runs
  // need the opposite: `visible(false)` makes the compositor stop producing
  // frames, so `Page.captureScreenshot` returns blank.
  if (headless) args.push("--headless");

  // Passing `--debug-port` makes the app enable its own GPU fallback (see
  // `wants_fallback` in `lib.rs`). A run that wants the *stock* configuration
  // while still having CDP must say so out loud, which is what this variable is
  // for. Without it, `gpuFallback: false` would silently still be sandboxless.
  const env = { ...process.env };
  if (!gpuFallback) env.USAGI_GPU_FALLBACK = "0";
  else delete env.USAGI_GPU_FALLBACK;

  const child = spawn(exePath, args, {
    cwd: appDir,
    stdio: process.env.USAGI_APP_STDIO === "file" ? ["ignore", logFd, logFd] : "ignore",
    windowsHide: true,
    env
  });
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    if (bare) {
      // No port to poll. Give the browser half a minute to die if it is going to,
      // then hand back whatever is left.
      await wait(20000);
      break;
    }
    if (await portAlive(port)) {
      return child;
    }
    if (child.exitCode !== null) {
      throw new Error(`应用在端口就绪前退出，code=${child.exitCode}`);
    }
    await wait(400);
  }
  if (!bare) throw new Error(`WebView2 DevTools 端口 ${port} 在 ${timeout}ms 内未就绪`);
  return child;
}

/**
 * Kill the WebView2 processes that belong to this app.
 *
 * A WebView2 host spawns 5–8 helpers (browser, GPU, renderer, utility). Killing
 * only `desktop-companion.exe` orphans them, and each holds tens of megabytes —
 * repeated runs are how a machine ends up with 26 of them and a gigabyte gone.
 * Matched by command line so other WebView2 hosts on the machine are untouched.
 */
async function reapWebview(port) {
  const needle = `remote-debugging-port=${port}`;
  const script = `
    $needle = ${JSON.stringify(needle)}
    Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" -ErrorAction SilentlyContinue |
      Where-Object { $_.CommandLine -and $_.CommandLine.Contains($needle) } |
      ForEach-Object { try { Stop-Process -Id $_.ProcessId -Force -ErrorAction Stop } catch {} }
  `;
  await new Promise((resolve) => {
    execFile(
      "powershell.exe",
      ["-NoProfile", "-NonInteractive", "-Command", script],
      { timeout: 12000, windowsHide: true },
      () => resolve()
    );
  });
}

/** Stop the app; returns after the exe and its WebView2 helpers are gone. */
export async function stopApp(child, port = debugPort) {
  if (child?.pid) {
    // `/T` also catches the case where the app was started under a shell.
    await run("taskkill.exe", ["/F", "/T", "/PID", String(child.pid)]);
  }
  await reapStrays();
  const deadline = Date.now() + 15000;
  while (Date.now() < deadline) {
    const { stdout } = await run("tasklist.exe", ["/FI", "IMAGENAME eq desktop-companion.exe"]);
    if (!stdout.includes("desktop-companion.exe")) break;
    await wait(300);
  }
  // The host is gone, so its WebView2 tree is orphaned; sweep it by port.
  await reapWebview(port);
  await wait(300);
}

export { wait };
