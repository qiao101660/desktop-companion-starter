// Shared headless-Edge driver for the Usagi acceptance scripts.
//
// Every check in this project runs against the real Vite dev server in headless
// Edge over CDP. The boilerplate (spawn, wait for the DevTools endpoint, message
// plumbing, screenshot capture) used to be copy-pasted per script; this module
// keeps one copy so a fix lands everywhere.
import { spawn } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";

const EDGE_CANDIDATES = [
  "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
  "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe"
];

export const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

export async function launchPreview(options = {}) {
  const {
    url = process.env.APP_URL ?? "http://127.0.0.1:1420/",
    width = 420,
    height = 680,
    debugPort = 9422,
    artifacts = path.resolve(process.cwd(), "tests", "artifacts")
  } = options;

  await mkdir(artifacts, { recursive: true });

  const edge = EDGE_CANDIDATES.find((candidate) => candidate);
  if (!edge) throw new Error("找不到 Edge，无法启动无头浏览器");

  const profile = path.join(process.env.TEMP ?? ".", `usagi-e2e-${process.pid}-${debugPort}`);
  const browser = spawn(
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

  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    ws.addEventListener("open", resolve, { once: true });
    ws.addEventListener("error", reject, { once: true });
  });

  let nextId = 0;
  const pending = new Map();
  const consoleErrors = [];

  ws.addEventListener("message", ({ data }) => {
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
  });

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
    browser.kill();
    await wait(120);
  }

  await cdp("Page.enable");
  await cdp("Runtime.enable");
  await cdp("Log.enable");
  await cdp("DOM.enable");
  await cdp("Emulation.setDeviceMetricsOverride", {
    width,
    height,
    deviceScaleFactor: 1,
    mobile: false
  });
  await cdp("Page.navigate", { url });

  return { cdp, evaluate, waitFor, screenshot, pointer, close, consoleErrors, artifacts };
}
