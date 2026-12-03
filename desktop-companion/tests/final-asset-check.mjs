// v2-final acceptance: real Three.js runtime regression for the final GLB.
// Verifies load, bones, animations, morph parity, GPU counters, transparency
// and white/dark desktop backgrounds. Self-contained: stages the GLB into
// /public for the run and removes it afterwards.
// Usage: node tests/final-asset-check.mjs   (requires npm run dev on :1420)
import { spawn } from "node:child_process";
import { copyFile, mkdir, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const projectRoot = path.resolve(here, "..");
const artifacts = path.join(here, "artifacts", "final-asset");
await mkdir(artifacts, { recursive: true });

const sourceGlb = path.resolve(projectRoot, "..", "assets/avatars/usagi/candidates/v2-final/usagi-v2-final.glb");
const stageDir = path.join(projectRoot, "public", "tmp-final");
await mkdir(stageDir, { recursive: true });
await copyFile(sourceGlb, path.join(stageDir, "usagi-v2-final.glb"));

const edge = "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe";
const pageUrl = process.env.APP_URL ?? "http://127.0.0.1:1420/";
const debugPort = 9451;
const profile = path.join(process.env.TEMP ?? ".", `usagi-final-${process.pid}`);

const browser = spawn(edge, [
  "--headless=new", `--remote-debugging-port=${debugPort}`,
  `--user-data-dir=${profile}`, "--no-first-run", "--no-default-browser-check",
  "--disable-background-networking", "--disable-component-update", "--disable-sync",
  "--no-sandbox", "--use-angle=swiftshader", "--enable-unsafe-swiftshader",
  "--window-size=440,700", "about:blank"
], { stdio: "ignore" });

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
  throw new Error("DevTools 端点未就绪");
}
const page = await findPage();
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((res, rej) => { ws.addEventListener("open", res, { once: true }); ws.addEventListener("error", rej, { once: true }); });

let id = 0;
const pending = new Map();
const errors = [];
ws.addEventListener("message", ({ data }) => {
  const e = JSON.parse(data);
  if (e.id) {
    const it = pending.get(e.id);
    if (!it) return;
    pending.delete(e.id);
    e.error ? it.reject(new Error(e.error.message)) : it.resolve(e.result);
  } else if (e.method === "Runtime.exceptionThrown") {
    errors.push(e.params.exceptionDetails.exception?.description ?? e.params.exceptionDetails.text);
  }
});
function cdp(method, params = {}) {
  const i = ++id;
  const p = new Promise((res, rej) => pending.set(i, { resolve: res, reject: rej }));
  ws.send(JSON.stringify({ id: i, method, params }));
  return p;
}
async function evaluate(expression) {
  const r = await cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
  return r.result.value;
}
async function waitFor(expr, label, t = 30000) {
  const d = Date.now() + t;
  while (Date.now() < d) { if (await evaluate(expr).catch(() => false)) return; await wait(200); }
  throw new Error(`等待超时：${label}`);
}
async function shot(name) {
  const r = await cdp("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  await writeFile(path.join(artifacts, name), Buffer.from(r.data, "base64"));
  console.log(`截图: ${name}`);
}
async function setBackdrop(css) {
  await evaluate(`(() => {
    document.documentElement.style.background = ${JSON.stringify(css)};
    document.body.style.background = ${JSON.stringify(css)};
    const app = document.querySelector('#app') || document.body.firstElementChild;
    if (app) app.style.background = ${JSON.stringify(css)};
  })()`);
}

// Freeze the animation controller before forcing any expression.
const MORPH_PROBE = `(async () => {
  const s = window.__usagiDebug;
  s.debugHoldExpressions(true);
  // Start from zero: the probe sets one expression at a time, so anything still
  // decaying from a previous reaction (the load-time happy bounce, or the
  // expression the previous probe step left behind) would be added to it and
  // make this sample depend on timing rather than on the asset.
  for (const name of ['blink', 'happy', 'surprised', 'sleepy']) s.debugSetExpression(name, 0);
  await new Promise(r => setTimeout(r, 600));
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
  await cdp("Page.enable");
  await cdp("Runtime.enable");
  await cdp("Emulation.setDeviceMetricsOverride", { width: 440, height: 700, deviceScaleFactor: 1, mobile: false });
  await cdp("Page.navigate", { url: pageUrl });
  await waitFor("document.querySelector('.avatar-canvas') !== null", "canvas 挂载");
  await waitFor("document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')", "模型加载");

  const report = { errors };

  // ---- shipped model baseline -------------------------------------------
  await evaluate(`window.__usagiDebug.setMode('idle')`);
  await wait(1500);
  report.shipped = {
    stats: await evaluate(`window.__usagiDebug.getRenderStats()`),
    morph: await evaluate(MORPH_PROBE),
    state: await evaluate(`(() => { const s = window.__usagiDebug.getDebugState(); return {
      bones: s.bones, height: s.modelHeight, grounded: s.modelGrounded,
      clips: s.animation.clips.map(c => c.name).sort(), bindingErrors: s.animation.bindingErrors.length }; })()`)
  };
  console.log(`shipped: bones=${report.shipped.state.bones} textures=${report.shipped.stats.memory.textures} calls=${report.shipped.stats.render.calls}`);

  // ---- final GLB ---------------------------------------------------------
  await evaluate(`(async () => { await window.__usagiDebug.loadModelFromUrl('/tmp-final/usagi-v2-final.glb', 'v2-final'); window.__usagiDebug.setMode('idle'); })()`);
  await wait(2200);
  await cdp("Emulation.setDefaultBackgroundColorOverride", { color: { r: 0, g: 0, b: 0, a: 0 } });
  await shot("runtime-transparent.png");

  report.final = {
    stats: await evaluate(`window.__usagiDebug.getRenderStats()`),
    morph: await evaluate(MORPH_PROBE),
    state: await evaluate(`(() => { const s = window.__usagiDebug.getDebugState(); return {
      bones: s.bones, height: s.modelHeight, grounded: s.modelGrounded,
      clips: s.animation.clips.map(c => c.name).sort(), bindingErrors: s.animation.bindingErrors.length }; })()`)
  };
  console.log(`final:   bones=${report.final.state.bones} textures=${report.final.stats.memory.textures} calls=${report.final.stats.render.calls}`);

  // ---- animation regression across all modes -----------------------------
  report.animationRegression = await evaluate(`(async () => {
    const s = window.__usagiDebug;
    const results = [];
    for (const mode of ['idle', 'happy', 'sleep', 'surprised', 'angry']) {
      s.setMode(mode);
      await new Promise(r => setTimeout(r, 700));
      const st = s.getDebugState();
      results.push({ mode, clips: st.animation.clips.length,
        bindingErrors: st.animation.bindingErrors.length,
        runningActions: st.animation.activeActions.length,
        earMotion: st.earRotations });
    }
    return results;
  })()`);

  // ---- backgrounds -------------------------------------------------------
  await cdp("Emulation.setDefaultBackgroundColorOverride", { color: { r: 255, g: 255, b: 255, a: 1 } });
  await setBackdrop("#ffffff");
  await wait(600);
  await shot("runtime-white.png");
  await cdp("Emulation.setDefaultBackgroundColorOverride", { color: { r: 24, g: 24, b: 27, a: 1 } });
  await setBackdrop("#18181b");
  await wait(600);
  await shot("runtime-dark.png");
  await setBackdrop("");

  // ---- assertions --------------------------------------------------------
  const morphNames = ["blink", "happy", "surprised", "sleepy"];
  report.morphParity = Object.fromEntries(morphNames.map(n =>
    [n, JSON.stringify(report.shipped.morph[n]) === JSON.stringify(report.final.morph[n])]));
  report.checks = {
    bones_23: report.final.state.bones === 23,
    clips_match: JSON.stringify(report.final.state.clips) === JSON.stringify(report.shipped.state.clips),
    grounded: report.final.state.grounded === true,
    no_binding_errors: report.final.state.bindingErrors === 0 && report.animationRegression.every(r => r.bindingErrors === 0),
    morph_parity: Object.values(report.morphParity).every(Boolean),
    draw_calls_unchanged: report.final.stats.render.calls === report.shipped.stats.render.calls,
    no_runtime_errors: errors.length === 0
  };
  report.errors = errors;
  await writeFile(path.join(artifacts, "report.json"), JSON.stringify(report, null, 2));

  console.log("checks:", JSON.stringify(report.checks));
  console.log(`运行时错误数: ${errors.length}`);
  if (!Object.values(report.checks).every(Boolean)) throw new Error("最终资产回归未通过");
  console.log("FINAL_ASSET_RUNTIME_OK");
} finally {
  browser.kill();
  ws.close();
  await rm(stageDir, { recursive: true, force: true }).catch(() => {});
}
