// Morph-target parity: shipped model vs b3-C, driven through the same code path.
import { spawn } from "node:child_process";
import { copyFile, mkdir, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const projectRoot = path.resolve(here, "..");
const artifacts = path.join(here, "artifacts", "material-b3");
await mkdir(artifacts, { recursive: true });

const candidateDir = path.resolve(projectRoot, "..", "assets/avatars/usagi/candidates/v2-b3/export");
const stageDir = path.join(projectRoot, "public", "tmp-b3");
await mkdir(stageDir, { recursive: true });
await copyFile(path.join(candidateDir, "usagi-v2-b3-C.glb"),
               path.join(stageDir, "usagi-v2-b3-C.glb"));

const edge = "C://Program Files (x86)//Microsoft//Edge//Application//msedge.exe";
const debugPort = 9449;
const profile = path.join(process.env.TEMP ?? ".", `usagi-morph-${process.pid}`);

const browser = spawn(edge, ["--headless=new", `--remote-debugging-port=${debugPort}`,
  `--user-data-dir=${profile}`, "--no-first-run", "--no-default-browser-check",
  "--no-sandbox", "--use-angle=swiftshader", "--enable-unsafe-swiftshader",
  "--window-size=440,700", "about:blank"], { stdio: "ignore" });

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
async function findPage() {
  const deadline = Date.now() + 25000;
  while (Date.now() < deadline) {
    try {
      const pages = await (await fetch(`http://127.0.0.1:${debugPort}/json/list`)).json();
      const p = pages.find((e) => e.type === "page");
      if (p) return p;
    } catch {}
    await wait(250);
  }
  throw new Error("DevTools 未就绪");
}
const page = await findPage();
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((res, rej) => { ws.addEventListener("open", res, { once: true }); ws.addEventListener("error", rej, { once: true }); });

let id = 0; const pending = new Map(); const errors = [];
ws.addEventListener("message", ({ data }) => {
  const e = JSON.parse(data);
  if (e.id) { const it = pending.get(e.id); if (!it) return; pending.delete(e.id); e.error ? it.reject(new Error(e.error.message)) : it.resolve(e.result); }
  else if (e.method === "Runtime.exceptionThrown") errors.push(e.params.exceptionDetails.text);
});
const cdp = (method, params = {}) => { const i = ++id; const p = new Promise((res, rej) => pending.set(i, { resolve: res, reject: rej })); ws.send(JSON.stringify({ id: i, method, params })); return p; };
async function evaluate(expression) {
  const r = await cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
  return r.result.value;
}
async function waitFor(expr, label, t = 30000) {
  const d = Date.now() + t;
  while (Date.now() < d) { if (await evaluate(expr).catch(() => false)) return; await wait(200); }
  throw new Error(`超时：${label}`);
}

/** Drive each known expression hard to 1.0 and read back the real morph weights. */
const PROBE = `(async () => {
  const s = window.__usagiDebug;
  // Freeze the controller first, otherwise its per-frame writes race the
  // forced value and the readback reflects the controller, not the binding.
  s.debugHoldExpressions(true);
  const out = {};
  for (const name of ['blink', 'happy', 'surprised', 'sleepy']) {
    out[name] = {};
    try {
      s.debugSetExpression(name, 1);
      await new Promise(r => setTimeout(r, 150));
      const w = s.getDebugState().morphWeights;
      for (const [k, v] of Object.entries(w)) out[name][k] = +v.toFixed(3);
    } catch (e) { out[name] = { error: String(e) }; }
    s.debugSetExpression(name, 0);
    await new Promise(r => setTimeout(r, 100));
  }
  s.debugHoldExpressions(false);
  return out;
})()`;

try {
  await cdp("Page.enable"); await cdp("Runtime.enable");
  await cdp("Emulation.setDeviceMetricsOverride", { width: 440, height: 700, deviceScaleFactor: 1, mobile: false });
  await cdp("Page.navigate", { url: process.env.APP_URL ?? "http://127.0.0.1:1420/" });
  await waitFor("document.querySelector('.avatar-canvas') !== null", "canvas");
  await waitFor("document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')", "模型");

  const result = {};
  result.shipped = await evaluate(PROBE);

  await evaluate(`(async () => { await window.__usagiDebug.loadModelFromUrl('/tmp-b3/usagi-v2-b3-C.glb','plush-C'); })()`);
  await wait(2000);
  result.b3_C = await evaluate(PROBE);

  result.errors = errors;
  await writeFile(path.join(artifacts, "morph-parity.json"), JSON.stringify(result, null, 2));
  console.log(JSON.stringify(result, null, 2));
} finally {
  browser.kill();
  ws.close();
  // Cleanup must never mask the actual test outcome.
  await rm(stageDir, { recursive: true, force: true }).catch(() => {});
}
