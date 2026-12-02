// v2-b3 step 4: verify A/B/C plush material candidates in the real Three.js runtime.
// Loads each candidate GLB through the same code path the app uses, captures the
// actual rendered result (transparent window included) and GPU resource counters.
// Usage: node tests/material-b3-check.mjs   (requires npm run dev on :1420)
import { spawn } from "node:child_process";
import { copyFile, mkdir, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const projectRoot = path.resolve(here, "..");
const artifacts = path.join(here, "artifacts", "material-b3");
await mkdir(artifacts, { recursive: true });

// Vite serves /public only, so stage the candidate GLBs there for the duration
// of the run and remove them afterwards (they must never ship with the app).
const candidateDir = path.resolve(projectRoot, "..", "assets/avatars/usagi/candidates/v2-b3/export");
const stageDir = path.join(projectRoot, "public", "tmp-b3");
await mkdir(stageDir, { recursive: true });
for (const v of ["A", "B", "C"]) {
  await copyFile(path.join(candidateDir, `usagi-v2-b3-${v}.glb`),
                 path.join(stageDir, `usagi-v2-b3-${v}.glb`));
}

const edge = "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe";
const pageUrl = process.env.APP_URL ?? "http://127.0.0.1:1420/";
const debugPort = 9447;
const profile = path.join(process.env.TEMP ?? ".", `usagi-material-b3-${process.pid}`);

const browser = spawn(edge, [
  "--headless=new",
  `--remote-debugging-port=${debugPort}`,
  `--user-data-dir=${profile}`,
  "--no-first-run", "--no-default-browser-check",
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
async function waitFor(expression, label, timeout = 30000) {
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

/** Force the page backdrop, so alpha-canvas composites over a known colour. */
async function setBackdrop(css) {
  await evaluate(`(() => {
    document.documentElement.style.background = ${JSON.stringify(css)};
    document.body.style.background = ${JSON.stringify(css)};
    const app = document.querySelector('#app') || document.body.firstElementChild;
    if (app) app.style.background = ${JSON.stringify(css)};
  })()`);
}

try {
  await cdp("Page.enable");
  await cdp("Runtime.enable");
  await cdp("Emulation.setDeviceMetricsOverride", { width: 440, height: 700, deviceScaleFactor: 1, mobile: false });
  await cdp("Page.navigate", { url: pageUrl });
  await waitFor("document.querySelector('.avatar-canvas') !== null", "canvas 挂载");
  await waitFor("document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')", "模型加载");

  const report = { variants: {}, errors: [], baseline: {} };

  // Reference: whatever the app ships today.
  await evaluate(`window.__usagiDebug.setMode('idle')`);
  await wait(1500);
  report.baseline = await evaluate(`window.__usagiDebug.getRenderStats()`);
  report.baseline.info = await evaluate(`(() => {
    const i = window.__usagiDebug.getInfo();
    return { format: i.format, meshes: i.meshes, bones: i.bones };
  })()`).catch(() => null);

  for (const variant of ["A", "B", "C"]) {
    await evaluate(`(async () => {
      await window.__usagiDebug.loadModelFromUrl('/tmp-b3/usagi-v2-b3-${variant}.glb', 'plush-${variant}');
      window.__usagiDebug.setMode('idle');
    })()`);
    await wait(2200);

    // true transparency: capture with an alpha-cleared page backdrop
    await cdp("Emulation.setDefaultBackgroundColorOverride", { color: { r: 0, g: 0, b: 0, a: 0 } });
    await shot(`runtime-${variant}-transparent.png`);

    const state = await evaluate(`window.__usagiDebug.getDebugState()`);
    const stats = await evaluate(`window.__usagiDebug.getRenderStats()`);
    report.variants[variant] = {
      stats,
      bones: state.bones,
      modelHeight: state.modelHeight,
      modelGrounded: state.modelGrounded,
      animations: state.animation.clips.map((c) => c.name).sort(),
      bindingErrors: state.animation.bindingErrors?.length ?? 0,
      morphWeightsSample: state.morphWeights
    };
    console.log(`${variant}: textures=${stats.memory.textures} geoms=${stats.memory.geometries} ` +
      `calls=${stats.render.calls} tris=${stats.render.triangles} bones=${state.bones}`);
  }

  // White and dark desktop backgrounds on the chosen candidate (C).
  await cdp("Emulation.setDefaultBackgroundColorOverride", { color: { r: 255, g: 255, b: 255, a: 1 } });
  await setBackdrop("#ffffff");
  await wait(600);
  await shot("runtime-C-white.png");

  await cdp("Emulation.setDefaultBackgroundColorOverride", { color: { r: 24, g: 24, b: 27, a: 1 } });
  await setBackdrop("#18181b");
  await wait(600);
  await shot("runtime-C-dark.png");
  await setBackdrop("");

  // Animation regression: drive every clip and confirm morph/bone bindings hold.
  const regression = await evaluate(`(async () => {
    const s = window.__usagiDebug;
    const clips = s.getDebugState().animation.clips.map(c => c.name);
    const results = [];
    for (const mode of ['idle', 'happy', 'sleep', 'surprised', 'angry']) {
      try {
        s.setMode(mode);
        await new Promise(r => setTimeout(r, 700));
        const st = s.getDebugState();
        results.push({
          mode,
          clips: st.animation.clips.length,
          bindingErrors: st.animation.bindingErrors.length,
          running: st.animation.activeActions.length,
          earMotion: st.earRotations,
          morphSample: Object.values(st.morphWeights).some(v => v > 0.001)
        });
      } catch (e) {
        results.push({ mode, error: String(e) });
      }
    }
    return { clipNames: clips, results };
  })()`);
  report.animationRegression = regression;
  report.errors = errors;

  await writeFile(path.join(artifacts, "report.json"), JSON.stringify(report, null, 2));
  console.log(`运行时错误数: ${errors.length}`);
  console.log("材质运行时验证完成");
} finally {
  browser.kill();
  ws.close();
  // Cleanup must never mask the actual test outcome.
  await rm(stageDir, { recursive: true, force: true }).catch(() => {});
}
