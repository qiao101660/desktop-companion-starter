// Visual check for the cartoon outline: captures with outline on and off.
// Usage: node tests/outline-check.mjs  (requires npm run dev on :1420)
import { spawn } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const artifacts = path.join(here, "artifacts", "outline");
await mkdir(artifacts, { recursive: true });

const edge = "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe";
const pageUrl = process.env.APP_URL ?? "http://127.0.0.1:1420/";
const debugPort = 9442;
const profile = path.join(process.env.TEMP ?? ".", `usagi-outline-${process.pid}`);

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
  console.log(`截图: ${file}`);
  return file;
}

try {
  await cdp("Page.enable");
  await cdp("Runtime.enable");
  await cdp("Emulation.setDeviceMetricsOverride", { width: 420, height: 680, deviceScaleFactor: 1, mobile: false });
  await cdp("Page.navigate", { url: pageUrl });

  await waitFor("document.querySelector('.avatar-canvas') !== null", "canvas 挂载");
  try {
    await waitFor("document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')", "模型加载", 20000);
  } catch (error) {
    const status = await evaluate("document.querySelector('.status-text')?.textContent ?? '无状态文本'");
    console.log(`状态文本: ${status}`);
    console.log(`运行时错误: ${errors.join(' | ') || '无'}`);
    throw error;
  }
  await wait(1200);

  const outlineCount = await evaluate(`(() => {
    const s = window.__usagiDebug;
    return s ? s.outlineMeshes?.length ?? -1 : -2;
  })()`);
  console.log(`描边外壳数量: ${outlineCount}`);

  await shot("outline-on.png");

  await evaluate(`window.__usagiDebug?.setOutline(false)`);
  await wait(600);
  await shot("outline-off.png");

  await evaluate(`window.__usagiDebug?.setOutline(true)`);
  await wait(400);

  console.log(`运行时错误数: ${errors.length}`);
  if (errors.length) console.log(errors.join("\n"));

  const report = { outlineCount, errors };
  await writeFile(path.join(artifacts, "report.json"), JSON.stringify(report, null, 2));
  if (outlineCount <= 0) throw new Error("描边外壳未生成");
  if (errors.length) throw new Error(`运行时错误: ${errors.length}`);
  console.log("描边检查通过");
} finally {
  browser.kill();
  ws.close();
}
