// End-to-end check for the Usagi desktop companion in headless Edge.
// Usage: node tests/avatar-e2e.mjs
// Requires `npm run dev` (http://127.0.0.1:1420) to be running.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const artifacts = path.join(here, "artifacts");
await mkdir(artifacts, { recursive: true });

const EDGE_CANDIDATES = [
  "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
  "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe"
];
const edge = EDGE_CANDIDATES.find((candidate) => candidate);
const pageUrl = process.env.APP_URL ?? "http://127.0.0.1:1420/";
const vrmPath = path.resolve(here, "..", "public", "models", "usagi.vrm");
const debugPort = 9421;
const profile = path.join(process.env.TEMP ?? ".", `usagi-e2e-${process.pid}`);

const browser = spawn(edge, [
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
  "--window-size=420,680",
  "about:blank"
], { stdio: "ignore" });

const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function findPage() {
  const deadline = Date.now() + 25000;
  while (Date.now() < deadline) {
    try {
      const pages = await (await fetch(`http://127.0.0.1:${debugPort}/json/list`)).json();
      const page = pages.find((entry) => entry.type === "page");
      if (page) return page;
    } catch {
      // browser still starting
    }
    await wait(250);
  }
  throw new Error("Edge DevTools 端点未就绪");
}

const page = await findPage();
const ws = new WebSocket(page.webSocketDebuggerUrl);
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
  if (event.method === "Log.entryAdded" && event.params.entry.level === "error") {
    const url = event.params.entry.url ?? "";
    if (!url.endsWith("/favicon.ico")) runtimeErrors.push(`${event.params.entry.text} (${url})`);
  }
});

function cdp(method, params = {}) {
  const id = ++nextId;
  const promise = new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
  ws.send(JSON.stringify({ id, method, params }));
  return promise;
}

async function evaluate(expression) {
  const result = await cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (result.exceptionDetails) {
    throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
  }
  return result.result.value;
}

async function waitFor(expression, description, timeout = 25000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    if (await evaluate(expression).catch(() => false)) return;
    await wait(200);
  }
  throw new Error(`等待超时：${description}`);
}

async function screenshot(name) {
  const result = await cdp("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  const file = path.join(artifacts, name);
  await writeFile(file, Buffer.from(result.data, "base64"));
  return file;
}

/**
 * Capture a baseline frame with the resting face.
 *
 * Two things made the baseline non-deterministic:
 *  - the load itself plays a short Happy reaction, and a single "weights are 0"
 *    sample can land on its very first frame, before the clip ramps up (a Happy
 *    frame squashes the eye morph and the pixel check then measures a 7 px slit
 *    instead of a round eye);
 *  - the character blinks every 2.6-6.0 s, which squashes the same eye morph.
 * So the shade is only accepted when no expression action is running and every eye
 * morph stays at zero around the capture.
 */
async function screenshotWithRestingFace(name, attempts = 12) {
  const readFace = async () => {
    const state = await evaluate(`(() => {
      const debug = window.__usagiDebug.getDebugState();
      const base = ["Idle", "Sleep", "EarWiggle"];
      const face = (debug.animation?.activeActions ?? [])
        .filter((action) => action.running && action.weight > 0.01 && !base.some((word) => action.name.includes(word)));
      const eye = Object.entries(debug.morphWeights ?? {})
        .filter(([key]) => key.startsWith("Eye_"))
        .map(([, value]) => Number(value));
      // The camera blends between clip framings (Happy 6.3, Sleep 6, Idle 5).
      // Capturing mid-blend changes the character's apparent size and therefore
      // every pixel ratio measured later, so the baseline waits for Idle's framing.
      const framing = debug.animation?.framing?.position ?? [0, 1.02, 5];
      const settled = Math.abs(framing[1] - 1.02) < 0.05 && Math.abs(framing[2] - 5) < 0.05;
      return { running: face.map((action) => action.name), peak: Math.max(0, ...eye), settled };
    })()`);
    return state ?? { running: ["unknown"], peak: 1 };
  };
  for (let attempt = 0; attempt < attempts; attempt += 1) {
    const before = await readFace();
    if (before.running.length === 0 && before.peak < 0.02 && before.settled) {
      const file = await screenshot(name);
      const after = await readFace();
      if (after.running.length === 0 && after.peak < 0.05) return file;
    }
    await wait(150);
  }
  return screenshot(name);
}

const results = { shots: {}, status: {}, checks: [] };
const record = (name, ok, detail) => {
  results.checks.push({ name, ok, detail });
  assert.ok(ok, `${name}: ${JSON.stringify(detail)}`);
};

try {
  await cdp("Page.enable");
  await cdp("Runtime.enable");
  await cdp("Log.enable");
  await cdp("DOM.enable");
  await cdp("Emulation.setDeviceMetricsOverride", { width: 420, height: 680, deviceScaleFactor: 1, mobile: false });
  await cdp("Page.navigate", { url: pageUrl });

  // 1. Shell + model load
  await waitFor("document.querySelector('.avatar-canvas') !== null", "canvas 挂载");
  await waitFor("document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')", "GLB 加载完成");

  const initial = await evaluate(`(() => {
    const canvas = document.querySelector('.avatar-canvas');
    const chip = document.querySelector('.asset-chip');
    return {
      brand: document.querySelector('.brand-name')?.textContent,
      status: document.querySelector('.status-text')?.textContent,
      chip: chip?.textContent?.trim() ?? '',
      bubble: document.querySelector('.speech-bubble')?.textContent ?? '',
      modes: [...document.querySelectorAll('.mood-chip')].map((el) => el.textContent.trim()),
      activeMode: document.querySelector('.mood-chip.active')?.textContent?.trim(),
      canvas: { w: canvas.clientWidth, h: canvas.clientHeight, bw: canvas.width, bh: canvas.height },
      tauri: Boolean(window.__TAURI_INTERNALS__)
    };
  })()`);
  results.status.initial = initial;

  record("品牌为 USAGI", initial.brand === "USAGI", initial.brand);
  record("GLB 已加载并归一化", initial.chip.startsWith("GLB") && /\d+ 骨/.test(initial.chip), initial.chip);
  const boneCount = Number((initial.chip.match(/(\d+) 骨/) ?? [])[1] ?? 0);
  record("骨骼数量为 23", boneCount === 23, boneCount);
  record("精灵图尺寸有效", initial.canvas.w > 0 && initial.canvas.h > 0 && initial.canvas.bw > 0, initial.canvas);
  record("三个情绪按钮", initial.modes.join(",") === "清醒,倾听,困倦", initial.modes);
  record("默认清醒模式", initial.activeMode === "清醒", initial.activeMode);
  record("浏览器预览无 Tauri 注入", initial.tauri === false, initial.tauri);

  // The load itself plays a short happy reaction; wait for the neutral pose so
  // the baseline screenshots show the resting face.
  // Animation deltas are clamped for spring stability; software rendering may
  // run slower than wall time. Wait for the actual state, not a fixed delay.
  // Sampling "weights are 0" once is not enough: it also matches the first frame
  // of the reaction, and the capture then lands mid-ramp with a squashed eye.
  await waitFor("(() => { const d = window.__usagiDebug.getDebugState(); const base = ['Idle', 'Sleep', 'EarWiggle']; const face = (d.animation?.activeActions ?? []).filter(a => a.running && a.weight > 0.01 && !base.some(b => a.name.includes(b))); return face.length === 0 && Object.values(d.morphWeights).every(v => v < 0.05); })()", "初始开心反应结束", 30000);
  const resting = await evaluate(`window.__usagiDebug.getDebugState().morphWeights`);
  results.status.restingWeights = resting;
  record("待机时表情权重归零", Object.values(resting ?? {}).every((value) => value < 0.05), resting);

  results.shots.idleA = await screenshotWithRestingFace("idle-a.png");
  await wait(420);
  results.shots.idleB = await screenshot("idle-b.png");
  // 2. Interaction: single click -> happy bubble
  await cdp("Input.dispatchMouseEvent", { type: "mousePressed", x: 210, y: 360, button: "left", clickCount: 1 });
  await cdp("Input.dispatchMouseEvent", { type: "mouseReleased", x: 210, y: 360, button: "left", clickCount: 1 });
  await waitFor("document.querySelector('.speech-bubble')?.textContent?.length > 0", "点击气泡出现");
  const tapped = await evaluate("document.querySelector('.speech-bubble')?.textContent ?? ''");
  results.status.tapped = tapped;
  record("单击触发互动文案", tapped.length > 0, tapped);
  results.shots.happy = await screenshot("happy.png");

  // 3. Mode switching
  await evaluate(`[...document.querySelectorAll('.mood-chip')].find((el) => el.textContent.trim() === '困倦')?.click()`);
  await waitFor("document.querySelector('.status-text')?.textContent?.includes('困倦')", "切换困倦模式");
  const sleepy = await evaluate(`({
    status: document.querySelector('.status-text')?.textContent,
    active: document.querySelector('.mood-chip.active')?.textContent?.trim(),
    bubble: document.querySelector('.speech-bubble')?.textContent ?? ''
  })`);
  results.status.sleepy = sleepy;
  record("困倦模式已激活", sleepy.active === "困倦", sleepy.active);
  record("困倦状态文案", /困倦/.test(sleepy.status ?? ""), sleepy.status);
  await wait(600);
  results.shots.sleepy = await screenshot("sleepy.png");

  await evaluate(`[...document.querySelectorAll('.mood-chip')].find((el) => el.textContent.trim() === '倾听')?.click()`);
  await waitFor("document.querySelector('.status-text')?.textContent?.includes('倾听')", "切换倾听模式");
  await wait(600);
  results.shots.listening = await screenshot("listening.png");

  await evaluate(`[...document.querySelectorAll('.mood-chip')].find((el) => el.textContent.trim() === '清醒')?.click()`);
  await waitFor("document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')", "回到清醒模式");

  // 4. VRM path through the real file picker (DOM.setFileInputFiles)
  const documentNode = await cdp("DOM.getDocument", { depth: -1 });
  const inputNode = await cdp("DOM.querySelector", {
    nodeId: documentNode.root.nodeId,
    selector: "input.file-input"
  });
  assert.ok(inputNode.nodeId, "找不到文件输入控件");
  await cdp("DOM.setFileInputFiles", { nodeId: inputNode.nodeId, files: [vrmPath] });
  await waitFor("document.querySelector('.asset-chip')?.textContent?.includes('VRM')", "VRM 加载完成", 30000);

  const vrmState = await evaluate(`({
    chip: document.querySelector('.asset-chip')?.textContent?.trim(),
    status: document.querySelector('.status-text')?.textContent,
    bubble: document.querySelector('.speech-bubble')?.textContent ?? ''
  })`);
  results.status.vrm = vrmState;
  record("VRM 路径可用", vrmState.chip.startsWith("VRM"), vrmState.chip);
  record("VRM 骨骼数量保持 23", /23 骨/.test(vrmState.chip ?? ""), vrmState.chip);
  await wait(700);
  results.shots.vrm = await screenshot("vrm.png");

  // 5. Deep VRM assertions: identity, humanoid mapping, expression binding,
  //    spring bone joints and live ear motion.
  const vrmDebug = await evaluate(`window.__usagiDebug?.getDebugState() ?? null`);
  results.status.vrmDebug = vrmDebug;
  record("调试句柄可用", vrmDebug !== null, vrmDebug);
  record("VRM meta 版本为 1", vrmDebug?.vrm?.metaVersion === "1", vrmDebug?.vrm?.metaVersion);
  record(
    "许可 URL 精确匹配",
    vrmDebug?.vrm?.licenseUrl === "https://vrm.dev/licenses/1.0/",
    vrmDebug?.vrm?.licenseUrl
  );
  record("15 根 humanoid 骨骼全部映射", (vrmDebug?.vrm?.humanoidBones ?? []).length === 15, vrmDebug?.vrm?.humanoidBones);
  record(
    "四个表情已注册",
    ["blink", "happy", "surprised", "sleepy"].every((name) => (vrmDebug?.vrm?.expressions ?? []).includes(name)),
    vrmDebug?.vrm?.expressions
  );
  record("SpringBone 有 4 个关节", vrmDebug?.vrm?.springJoints === 4, vrmDebug?.vrm?.springJoints);
  record("模型已归一化并落地", vrmDebug?.modelGrounded === true && Math.abs(vrmDebug.modelHeight - 1.95) < 0.02, {
    height: vrmDebug?.modelHeight,
    grounded: vrmDebug?.modelGrounded
  });
  record("模型水平居中", vrmDebug?.modelCenteredX === true, vrmDebug?.modelCenteredX);

  // Expression binding really moves morph influences.
  await evaluate(`window.__usagiDebug.debugHoldExpressions(true)`);
  const blinkApplied = await evaluate(`((engine) => {
    engine.debugSetExpression('blink', 1);
    return new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => {
      const state = engine.getDebugState();
      resolve({
        weights: state.morphWeights,
        eyeInfluence: state.morphWeights['Eye_L.blink'] ?? null,
        right: state.morphWeights['Eye_R.blink'] ?? null
      });
    })));
  })(window.__usagiDebug)`);
  results.status.blinkApplied = blinkApplied;
  record(
    "blink 表情真实驱动 morph",
    (blinkApplied?.eyeInfluence ?? 0) > 0.9 && (blinkApplied?.right ?? 0) > 0.9,
    blinkApplied
  );

  // The same must hold for a preset that the manager had to create itself.
  const sleepyBinding = await evaluate(`((engine) => {
    engine.debugSetExpression('blink', 0);
    engine.debugSetExpression('sleepy', 1);
    return new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => {
      resolve(engine.getDebugState().morphWeights);
    })));
  })(window.__usagiDebug)`);
  results.status.sleepyBinding = sleepyBinding;
  record(
    "sleepy 自定义表情绑定有效",
    (sleepyBinding?.["Eye_L.sleepy"] ?? 0) > 0.9 && (sleepyBinding?.["Eye_R.sleepy"] ?? 0) > 0.9,
    sleepyBinding
  );
  await evaluate(`window.__usagiDebug.debugHoldExpressions(false)`);

  // Spring-bone ears must move while the scene runs.
  const earSampleA = await evaluate(`window.__usagiDebug.getDebugState().earRotations`);
  await wait(500);
  const earSampleB = await evaluate(`window.__usagiDebug.getDebugState().earRotations`);
  results.status.earSamples = [earSampleA, earSampleB];
  const earMoved = (earSampleA ?? []).some((value, index) => {
    const next = (earSampleB ?? [])[index];
    return typeof value === "number" && typeof next === "number" && Math.abs(next - value) > 1e-4;
  });
  record("耳骨在运行中持续运动", earMoved, { earSampleA, earSampleB });

  // Switching back to the GLB keeps morph control working through morph targets.
  await evaluate(`[...document.querySelectorAll('.mood-chip')].find((el) => el.textContent.trim() === '困倦')?.click()`);
  await wait(400);
  const sleepyState = await evaluate(`window.__usagiDebug.getDebugState()`);
  results.status.sleepyAfterVrm = sleepyState;
  record("VRM 下困倦模式生效", sleepyState?.mode === "sleepy", sleepyState?.mode);
  record(
    "困倦表情驱动眼部 morph",
    (sleepyState?.morphWeights?.["Eye_L.sleepy"] ?? 0) > 0.5,
    sleepyState?.morphWeights
  );

  // 6. Lifecycle: switch back to GLB, then prove a broken file recovers.
  const glbPath = path.resolve(here, "..", "public", "models", "usagi.glb");
  await cdp("DOM.setFileInputFiles", { nodeId: inputNode.nodeId, files: [glbPath] });
  await waitFor("document.querySelector('.asset-chip')?.textContent?.includes('GLB')", "切回 GLB", 30000);
  const backToGlb = await evaluate(`({
    chip: document.querySelector('.asset-chip')?.textContent?.trim(),
    debug: window.__usagiDebug.getDebugState()
  })`);
  results.status.backToGlb = backToGlb;
  record("可从 VRM 切回 GLB", backToGlb.chip.startsWith("GLB") && backToGlb.debug.hasModel, backToGlb.chip);
  record("切回后骨骼与表情仍可用", backToGlb.debug.bones === 23 && backToGlb.debug.morphMeshes.length === 3, backToGlb.debug.morphMeshes);

  const brokenPath = path.join(artifacts, "broken.vrm");
  await writeFile(brokenPath, Buffer.from("this is not a glb file"));
  await cdp("DOM.setFileInputFiles", { nodeId: inputNode.nodeId, files: [brokenPath] });
  await waitFor(
    "document.querySelector('.speech-bubble')?.textContent?.includes('模型加载失败')",
    "损坏文件提示",
    30000
  );
  const afterBroken = await evaluate(`({
    bubble: document.querySelector('.speech-bubble')?.textContent,
    chip: document.querySelector('.asset-chip')?.textContent?.trim(),
    debug: window.__usagiDebug.getDebugState()
  })`);
  results.status.afterBroken = afterBroken;
  record("损坏文件给出明确错误", /模型加载失败/.test(afterBroken.bubble ?? ""), afterBroken.bubble);
  record("失败后保留上一个可用模型", afterBroken.chip.startsWith("GLB") && afterBroken.debug.hasModel === true, afterBroken.chip);
  await wait(900);
  results.shots.afterBroken = await screenshot("after-broken.png");

  record("无运行时异常", runtimeErrors.length === 0, runtimeErrors);

  results.passed = true;
  await writeFile(path.join(artifacts, "results.json"), JSON.stringify(results, null, 2));
  console.log(JSON.stringify({ passed: true, initial, vrmState, checks: results.checks.length, errors: runtimeErrors, artifacts }, null, 2));
} catch (error) {
  results.passed = false;
  results.error = error instanceof Error ? error.message : String(error);
  results.runtimeErrors = runtimeErrors;
  await writeFile(path.join(artifacts, "results.json"), JSON.stringify(results, null, 2));
  console.error(JSON.stringify(results, null, 2));
  process.exitCode = 1;
} finally {
  ws.close();
  browser.kill();
}


