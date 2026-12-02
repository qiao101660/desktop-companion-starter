// v2 brief step 2: outline A/B comparison under identical lighting.
// A = reduced outline, B = no silhouette outline (face details remain).
// Usage: node tests/outline-ab-check.mjs  (requires npm run dev on :1420)
import { spawn } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const projectRoot = path.resolve(here, "..");
const artifacts = path.join(here, "artifacts", "outline-ab");
await mkdir(artifacts, { recursive: true });

const edge = "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe";
const pageUrl = process.env.APP_URL ?? "http://127.0.0.1:1420/";
const debugPort = 9443;
const profile = path.join(process.env.TEMP ?? ".", `usagi-outline-ab-${process.pid}`);

const browser = spawn(edge, [
  "--headless=new",
  `--remote-debugging-port=${debugPort}`,
  `--user-data-dir=${profile}`,
  "--no-first-run", "--no-default-browser-check",
  "--disable-background-networking", "--disable-component-update", "--disable-sync",
  "--no-sandbox", "--use-angle=swiftshader", "--enable-unsafe-swiftshader",
  "--window-size=420,680", "about:blank"
], { stdio: "ignore" });

const wait = (ms) => new Promise((r) => setTimeout(r, ms));

async function findPage() {
  const deadline = Date.now() + 25000;
  while (Date.now() < deadline) {
    try {
      const pages = await (await fetch(`http://127.0.0.1:${debugPort}/json/list`)).json();
      const page = pages.find((e) => e.type === "page");
      if (page) return page;
    } catch {}
    await wait(250);
  }
  throw new Error("DevTools 端点未就绪");
}

const page = await findPage();
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  ws.addEventListener("open", resolve, { once: true });
  ws.addEventListener("error", reject, { once: true });
});

let nextId = 0;
const pending = new Map();
const errors = [];
ws.addEventListener("message", ({ data }) => {
  const event = JSON.parse(data);
  if (event.id) {
    const item = pending.get(event.id);
    if (!item) return;
    pending.delete(event.id);
    if (event.error) item.reject(new Error(event.error.message));
    else item.resolve(event.result);
  } else if (event.method === "Runtime.exceptionThrown") {
    errors.push(event.params.exceptionDetails.exception?.description ?? event.params.exceptionDetails.text);
  }
});

function cdp(method, params = {}) {
  const id = ++nextId;
  const promise = new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
  ws.send(JSON.stringify({ id, method, params }));
  return promise;
}
async function evaluate(expression) {
  const r = await cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
  return r.result.value;
}
async function waitFor(expression, label, timeout = 25000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    if (await evaluate(expression).catch(() => false)) return;
    await wait(200);
  }
  throw new Error(`等待超时：${label}`);
}
async function shot(name) {
  const r = await cdp("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  const file = path.join(artifacts, name);
  await writeFile(file, Buffer.from(r.data, "base64"));
  console.log(`截图: ${name}`);
  return file;
}

try {
  await cdp("Page.enable");
  await cdp("Runtime.enable");
  await cdp("Emulation.setDeviceMetricsOverride", { width: 420, height: 680, deviceScaleFactor: 1, mobile: false });
  await cdp("Page.navigate", { url: pageUrl });
  await waitFor("document.querySelector('.avatar-canvas') !== null", "canvas 挂载");
  await waitFor("document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')", "模型加载");

  // Freeze animation into a stable neutral-ish frame for a fair comparison.
  await evaluate(`(() => {
    const s = window.__usagiDebug;
    s.setMode('idle');
  })()`);
  await wait(1600);

  // Original outline
  await evaluate(`window.__usagiDebug?.setOutline(true); window.__usagiDebug?.setOutlineWidth(0.018)`);
  await wait(500);
  await shot("outline-original.png");

  // A: reduced outline
  await evaluate(`window.__usagiDebug?.setOutline(true); window.__usagiDebug?.setOutlineWidth(0.008)`);
  await wait(500);
  await shot("outline-A-reduced.png");

  // B: no silhouette outline (face line art is geometry, stays intact)
  await evaluate(`window.__usagiDebug?.setOutline(false)`);
  await wait(500);
  await shot("outline-B-none.png");

  console.log(`运行时错误数: ${errors.length}`);
  const report = { outlineWidths: { original: 0.018, A: 0.008, B: 0 }, errors };
  await writeFile(path.join(artifacts, "report.json"), JSON.stringify(report, null, 2));
  if (errors.length) throw new Error(`运行时错误: ${errors.length}`);
  console.log("A/B 对比截图完成");
} finally {
  browser.kill();
  ws.close();
}
