// Shared headless-Edge driver for the Usagi acceptance scripts.
//
// Every check in this project runs against the real Vite dev server in headless
// Edge over CDP. The boilerplate (spawn, wait for the DevTools endpoint, message
// plumbing, screenshot capture) used to be copy-pasted per script; this module
// keeps one copy so a fix lands everywhere.
import { execFile, spawn } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";

const EDGE_CANDIDATES = [
  "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
  "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe"
];

export const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/**
 * Kill every Edge/WebView2 process whose command line mentions `profileDir`.
 *
 * A headless Edge tree is 6–8 processes; `child.kill()` only reaches the
 * launcher, so repeated acceptance runs used to leave dozens of renderers
 * behind holding a gigabyte or more. CIM is the only API that exposes another
 * process's command line, and the private `--user-data-dir` is a reliable key.
 */
async function killByProfile(profileDir) {
  const script = `
    $needle = ${JSON.stringify(profileDir.toLowerCase())}
    $killed = 0
    Get-CimInstance Win32_Process -Filter "Name='msedge.exe'" -ErrorAction SilentlyContinue |
      Where-Object { $_.CommandLine -and $_.CommandLine.ToLower().Contains($needle) } |
      ForEach-Object {
        try { Stop-Process -Id $_.ProcessId -Force -ErrorAction Stop; $killed++ } catch {}
      }
    Write-Output $killed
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

export async function launchPreview(options = {}) {
  const {
    url = process.env.APP_URL ?? "http://127.0.0.1:1420/",
    width = 420,
    height = 680,
    debugPort = 9422,
    artifacts = path.resolve(process.cwd(), "tests", "artifacts"),
    // Attach to an already-running debug endpoint instead of spawning Edge.
    // The Tauri app's WebView2 speaks the same CDP once
    // `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=<n>` is set,
    // which is the only way to observe the *real* IPC transport rather than the
    // browser mock.
    attach = false
  } = options;

  await mkdir(artifacts, { recursive: true });

  let browser = { kill() {} };
  // Declared outside the spawn branch because `close()` needs it to sweep the
  // process tree; in attach mode there is no tree of ours to sweep.
  let profile = null;
  if (!attach) {
    const edge = EDGE_CANDIDATES.find((candidate) => candidate);
    if (!edge) throw new Error("找不到 Edge，无法启动无头浏览器");

    profile = path.join(process.env.TEMP ?? ".", `usagi-e2e-${process.pid}-${debugPort}`);
    browser = spawn(
      edge,
      [
        "--headless=new",
        `--remote-debugging-port=${debugPort}`,
        `--user-data-dir=${profile}`,
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-background-networking",
        "--disable-component-update",
        "--disable-sync",
        "--no-sandbox",
        "--use-angle=swiftshader",
        "--enable-unsafe-swiftshader",
        `--window-size=${width},${height}`,
        "about:blank"
      ],
      { stdio: "ignore" }
    );
  }

  const deadline = Date.now() + 25000;
  let page = null;
  while (Date.now() < deadline && !page) {
    try {
      const pages = await (await fetch(`http://127.0.0.1:${debugPort}/json/list`)).json();
      page = pages.find((entry) => entry.type === "page") ?? null;
    } catch {
      // browser still starting
    }
    if (!page) await wait(250);
  }
  if (!page) {
    browser.kill();
    throw new Error("Edge DevTools 端点未就绪");
  }

  let ws = null;
  let nextId = 0;
  let pending = new Map();
  const consoleErrors = [];
  // Handlers registered through `on()` survive reconnects, because a page
  // reload replaces the CDP session but not the caller's interest.
  const listeners = [];

  function wire(socket) {
    socket.addEventListener("message", ({ data }) => {
      const event = JSON.parse(data);
      if (event.id) {
        const item = pending.get(event.id);
        if (!item) return;
        pending.delete(event.id);
        if (event.error) item.reject(new Error(event.error.message));
        else item.resolve(event.result);
        return;
      }
      if (event.method === "Runtime.exceptionThrown") {
        consoleErrors.push(
          event.params.exceptionDetails.exception?.description ?? event.params.exceptionDetails.text
        );
      }
      if (event.method === "Log.entryAdded" && event.params.entry.level === "error") {
        const url = event.params.entry.url ?? "";
        if (!url.endsWith("/favicon.ico")) consoleErrors.push(`${event.params.entry.text} (${url})`);
      }
      for (const listener of listeners) listener(event);
    });
  }

  async function open() {
    ws = new WebSocket(page.webSocketDebuggerUrl);
    pending = new Map();
    await new Promise((resolve, reject) => {
      ws.addEventListener("open", resolve, { once: true });
      ws.addEventListener("error", reject, { once: true });
    });
    wire(ws);
  }

  await open();

  function cdp(method, params = {}) {
    const id = ++nextId;
    const promise = new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
    ws.send(JSON.stringify({ id, method, params }));
    return promise;
  }

  async function evaluate(expression) {
    const result = await cdp("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true
    });
    if (result.exceptionDetails) {
      throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
    }
    return result.result.value;
  }

  async function waitFor(expression, description, timeout = 30000) {
    const until = Date.now() + timeout;
    while (Date.now() < until) {
      if (await evaluate(expression).catch(() => false)) return true;
      await wait(150);
    }
    throw new Error(`等待超时：${description}`);
  }

  /**
   * Reload the page and re-attach.
   *
   * A WebView2/Edge page target is *replaced* on reload — the old
   * `webSocketDebuggerUrl` goes away — so the CDP session has to be rebuilt.
   * Without this, "page reload keeps one listener" could not be tested against
   * the native window at all.
   */
  async function reload(timeout = 25000) {
    await cdp("Page.reload", { ignoreCache: false }).catch(() => {});
    try {
      ws.close();
    } catch {
      // already gone
    }
    const until = Date.now() + timeout;
    while (Date.now() < until) {
      try {
        const pages = await (await fetch(`http://127.0.0.1:${debugPort}/json/list`)).json();
        const next = pages.find((entry) => entry.type === "page");
        if (next) {
          page = next;
          await open();
          await cdp("Page.enable");
          await cdp("Runtime.enable");
          await cdp("Log.enable");
          await cdp("DOM.enable");
          return true;
        }
      } catch {
        // target not back yet
      }
      await wait(200);
    }
    throw new Error("重载后 DevTools 端点未恢复");
  }

  /** Subscribe to raw CDP events; survives reloads. Returns an unsubscribe fn. */
  function on(handler) {
    listeners.push(handler);
    return () => {
      const index = listeners.indexOf(handler);
      if (index >= 0) listeners.splice(index, 1);
    };
  }

  async function screenshot(name) {
    const result = await cdp("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
    const file = path.join(artifacts, name);
    await writeFile(file, Buffer.from(result.data, "base64"));
    return file;
  }

  /** Dispatch a trusted-ish pointer sequence at viewport coordinates. */
  async function pointer(type, x, y, extra = {}) {
    await cdp("Input.dispatchMouseEvent", {
      type,
      x,
      y,
      button: type === "mouseMoved" ? "none" : "left",
      buttons: type === "mouseReleased" ? 0 : 1,
      clickCount: 1,
      pointerType: "mouse",
      ...extra
    });
  }

  async function close() {
    try {
      ws.close();
    } catch {
      // already closed
    }
    if (!attach) {
      // Edge is a multi-process browser: killing the launcher leaves renderer,
      // GPU and utility children behind, each holding memory. Kill the launcher,
      // then sweep by this run's private profile directory — the one thing every
      // process in this run has in common.
      browser.kill();
      await wait(150);
      await killByProfile(profile);
    }
    await wait(120);
  }

  await cdp("Page.enable");
  await cdp("Runtime.enable");
  await cdp("Log.enable");
  await cdp("DOM.enable");
  if (!attach) {
    // Attached mode keeps the app's own window size; overriding it would
    // measure a layout the user never sees.
    await cdp("Emulation.setDeviceMetricsOverride", {
      width,
      height,
      deviceScaleFactor: 1,
      mobile: false
    });
    await cdp("Page.navigate", { url });
  }

  return {
    cdp,
    evaluate,
    waitFor,
    reload,
    on,
    screenshot,
    pointer,
    close,
    consoleErrors,
    artifacts
  };
}
