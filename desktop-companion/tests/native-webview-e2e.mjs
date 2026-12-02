// Native WebView2 verification: connects to the running Tauri window through
// its DevTools port and asserts the real desktop app renders the character.
//
// Start the app first with the port enabled:
//   $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS='--remote-debugging-port=9333'
//   npm run tauri -- dev
// Then: node tests/native-webview-e2e.mjs
import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const artifacts = path.join(here, "artifacts");
await mkdir(artifacts, { recursive: true });
const port = Number(process.env.WEBVIEW2_DEBUG_PORT ?? 9333);
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function findTarget() {
  // A window-config change can trigger a Rust rebuild before WebView starts.
  const deadline = Date.now() + 120000;
  while (Date.now() < deadline) {
    try {
      const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
      const page = targets.find((entry) => entry.type === "page");
      if (page) return page;
    } catch {
      // WebView2 still starting
    }
    await wait(400);
  }
  throw new Error(`WebView2 DevTools 端口 ${port} 不可用；请带 --remote-debugging-port 启动应用`);
}

const target = await findTarget();
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  ws.addEventListener("open", resolve, { once: true });
  ws.addEventListener("error", reject, { once: true });
});

let nextId = 0;
const pending = new Map();
const runtimeErrors = [];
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
    runtimeErrors.push(event.params.exceptionDetails.exception?.description ?? event.params.exceptionDetails.text);
  }
});

const cdp = (method, params = {}) => {
  const id = ++nextId;
  const promise = new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
  ws.send(JSON.stringify({ id, method, params }));
  return promise;
};

const evaluate = async (expression) => {
  const result = await cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
  return result.result.value;
};

const checks = [];
const record = (name, ok, detail) => {
  checks.push({ name, ok, detail });
  assert.ok(ok, `${name}: ${JSON.stringify(detail)}`);
};

try {
  await cdp("Page.enable");
  await cdp("Runtime.enable");
  // Reload so a freshly synced asset is tested, not an old in-memory model.
  await cdp("Page.reload", { ignoreCache: true });
  await wait(600);

  const deadline = Date.now() + 30000;
  let ready = false;
  while (Date.now() < deadline) {
    ready = await evaluate(
      "Boolean(document.querySelector('.avatar-canvas') && window.__usagiDebug?.getDebugState().hasModel)"
    ).catch(() => false);
    if (ready) break;
    await wait(300);
  }
  record("原生 WebView 已加载乌萨奇模型", ready, ready);

  // Reset to the neutral mood so checks do not depend on the previous run.
  await evaluate(`[...document.querySelectorAll('.mood-chip')].find((el) => el.textContent.trim() === '清醒')?.click()`);
  await wait(1900);

  const state = await evaluate(`(() => {
    const canvas = document.querySelector('.avatar-canvas');
    const debug = window.__usagiDebug?.getDebugState() ?? null;
    return {
      url: location.href,
      tauri: Boolean(window.__TAURI_INTERNALS__),
      title: document.title,
      status: document.querySelector('.status-text')?.textContent,
      chip: document.querySelector('.asset-chip')?.textContent?.trim(),
      brand: document.querySelector('.brand-name')?.textContent,
      buttons: [...document.querySelectorAll('button')].map((el) => el.textContent.trim() || el.title),
      canvas: { css: [canvas?.clientWidth, canvas?.clientHeight], buffer: [canvas?.width, canvas?.height] },
      debug,
      window: { w: window.innerWidth, h: window.innerHeight, dpr: window.devicePixelRatio }
    };
  })()`);

  record("运行的是 Tauri 原生 WebView", state.tauri === true, state.tauri);
  record("紧凑窗口内容尺寸为 200×324", Math.abs(state.window.w - 200) <= 1 && Math.abs(state.window.h - 324) <= 1, state.window);
  record("品牌与状态栏正确", state.brand === "USAGI" && /乌萨奇已就绪/.test(state.status ?? ""), {
    brand: state.brand,
    status: state.status
  });
  record("模型为 GLB 且 23 骨", /^GLB/.test(state.chip ?? "") && /23 骨/.test(state.chip ?? ""), state.chip);
  record("调试可见模型已归一化", state.debug?.modelGrounded === true && Math.abs((state.debug?.modelHeight ?? 0) - 1.95) < 0.02, state.debug?.modelHeight);
  const hasImport = state.buttons.some((label) => label.includes("导入角色"));
  record("原生窗口按钮齐全", hasImport && state.buttons.includes("－") && state.buttons.includes("×"), state.buttons);

  // Screenshot straight from the WebView: transparent background preserved.
  const shot = await cdp("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  const file = path.join(artifacts, "native-webview.png");
  await writeFile(file, Buffer.from(shot.data, "base64"));

  // Interaction inside the native window.
  const beforeTap = await evaluate("document.querySelector('.speech-bubble')?.textContent ?? ''");
  const point = { x: state.window.w / 2, y: state.window.h * 0.53 };
  await cdp("Input.dispatchMouseEvent", { type: "mousePressed", ...point, button: "left", clickCount: 1 });
  await cdp("Input.dispatchMouseEvent", { type: "mouseReleased", ...point, button: "left", clickCount: 1 });
  await wait(400);
  const bubble = await evaluate("document.querySelector('.speech-bubble')?.textContent ?? ''");
  record("原生窗口内点击角色有反馈", bubble.length > 0 && bubble !== beforeTap, bubble);

  await evaluate(`[...document.querySelectorAll('.mood-chip')].find((el) => el.textContent.trim() === '困倦')?.click()`);
  await wait(700);
  const sleepyState = await evaluate(`({
    status: document.querySelector('.status-text')?.textContent,
    active: document.querySelector('.mood-chip.active')?.textContent?.trim(),
    weights: window.__usagiDebug?.getDebugState().morphWeights
  })`);
  record("原生窗口困倦模式生效", sleepyState.active === "困倦" && (sleepyState.weights?.["Eye_L.sleepy"] ?? 0) > 0.5, sleepyState);

  record("无运行时异常", runtimeErrors.length === 0, runtimeErrors);

  const report = { passed: true, checks, state: { ...state, debug: state.debug }, screenshot: file };
  await writeFile(path.join(artifacts, "native-webview-results.json"), JSON.stringify(report, null, 2));
  console.log(JSON.stringify({ passed: true, url: state.url, chip: state.chip, checks: checks.length, screenshot: file }, null, 2));
} catch (error) {
  await writeFile(
    path.join(artifacts, "native-webview-results.json"),
    JSON.stringify({ passed: false, checks, error: String(error), runtimeErrors }, null, 2)
  );
  console.error(JSON.stringify({ passed: false, error: String(error), checks, runtimeErrors }, null, 2));
  process.exitCode = 1;
} finally {
  ws.close();
}
