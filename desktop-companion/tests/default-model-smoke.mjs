// Post-replacement smoke test: the app's DEFAULT model URL must now load the
// v2-final asset. No explicit loadModelFromUrl here - this checks the real
// startup path in AvatarStage.vue.
import { spawn } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const artifacts = path.join(here, "artifacts", "final-asset");
await mkdir(artifacts, { recursive: true });

const edge = "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe";
const debugPort = 9453;
const profile = path.join(process.env.TEMP ?? ".", `usagi-smoke-${process.pid}`);
const browser = spawn(edge, ["--headless=new", `--remote-debugging-port=${debugPort}`,
  `--user-data-dir=${profile}`, "--no-first-run", "--no-default-browser-check",
  "--no-sandbox", "--use-angle=swiftshader", "--enable-unsafe-swiftshader",
  "--window-size=440,700", "about:blank"], { stdio: "ignore" });

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
async function findPage() {
  const d = Date.now() + 25000;
  while (Date.now() < d) {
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
const cdp = (m, p = {}) => { const i = ++id; const q = new Promise((res, rej) => pending.set(i, { resolve: res, reject: rej })); ws.send(JSON.stringify({ id: i, method: m, params: p })); return q; };
async function evalJs(expression) {
  const r = await cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
  return r.result.value;
}

try {
  await cdp("Page.enable"); await cdp("Runtime.enable");
  await cdp("Emulation.setDeviceMetricsOverride", { width: 440, height: 700, deviceScaleFactor: 1, mobile: false });
  await cdp("Page.navigate", { url: process.env.APP_URL ?? "http://127.0.0.1:1420/" });
  const deadline = Date.now() + 30000;
  while (Date.now() < deadline) {
    if (await evalJs(`document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')`).catch(() => false)) break;
    await wait(250);
  }
  await wait(1200);

  const state = await evalJs(`(() => {
    const s = window.__usagiDebug;
    const d = s.getDebugState();
    return {
      ready: document.querySelector('.status-text')?.textContent ?? '',
      bones: d.bones, grounded: d.modelGrounded, height: d.modelHeight,
      clips: d.animation.clips.map(c => c.name).sort(),
      bindingErrors: d.animation.bindingErrors.length,
      stats: s.getRenderStats()
    };
  })()`);

  // A v2-final asset carries 2 embedded maps -> >4 GPU textures. The old
  // shipped model had exactly 4. This is the positive proof the swap landed.
  const checks = {
    model_ready: state.ready.includes("乌萨奇已就绪"),
    bones_23: state.bones === 23,
    grounded: state.grounded === true,
    clips_5: state.clips.length === 5,
    no_binding_errors: state.bindingErrors === 0,
    micro_fuzz_textures_present: state.stats.memory.textures > 4,
    draw_calls_22: state.stats.render.calls === 22,
    no_runtime_errors: errors.length === 0
  };
  const shot = await cdp("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  await writeFile(path.join(artifacts, "smoke-default-model.png"), Buffer.from(shot.data, "base64"));
  const report = { state, checks, errors };
  await writeFile(path.join(artifacts, "smoke-report.json"), JSON.stringify(report, null, 2));
  console.log(JSON.stringify(report, null, 2));
  if (!Object.values(checks).every(Boolean)) throw new Error("默认模型冒烟测试未通过");
  console.log("DEFAULT_MODEL_SMOKE_OK");
} finally { browser.kill(); ws.close(); }
