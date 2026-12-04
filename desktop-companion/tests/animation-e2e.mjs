// Independent real-GLB AnimationMixer regression. Requires the existing dev server.
// node tests/animation-e2e.mjs (optional APP_URL)
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { access, mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const artifacts = path.join(here, "artifacts", "animation");
await mkdir(artifacts, { recursive: true });
let edge;
for (const candidate of ["C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe", "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe"]) {
  if (await access(candidate).then(() => true, () => false)) { edge = candidate; break; }
}
assert.ok(edge, "Microsoft Edge is required");
const port = 9523;
const browser = spawn(edge, ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${path.join(process.env.TEMP ?? here, `usagi-animation-${process.pid}`)}`, "--no-first-run", "--no-default-browser-check", "--no-sandbox", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "about:blank"], { stdio: "ignore" });
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let ws;
const errors = [];
const warnings = [];
const checks = [];
const state = {};
const record = (name, ok, detail) => { checks.push({ name, ok, detail }); assert.ok(ok, `${name}: ${JSON.stringify(detail)}`); };
try {
  let page;
  for (let attempt = 0; attempt < 100; attempt++) {
    try { page = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((item) => item.type === "page"); } catch {}
    if (page) break;
    await delay(200);
  }
  assert.ok(page, "Edge DevTools endpoint did not start");
  ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { ws.addEventListener("open", resolve, { once: true }); ws.addEventListener("error", reject, { once: true }); });
  let nextId = 0;
  const pending = new Map();
  ws.addEventListener("message", ({ data }) => {
    const event = JSON.parse(data);
    if (event.id) {
      const item = pending.get(event.id);
      if (!item) return;
      pending.delete(event.id);
      if (event.error) item.reject(new Error(event.error.message)); else item.resolve(event.result);
    } else if (event.method === "Runtime.exceptionThrown") errors.push(event.params.exceptionDetails.exception?.description ?? event.params.exceptionDetails.text);
    else if (event.method === "Runtime.consoleAPICalled") {
      const text = event.params.args.map((arg) => arg.value ?? arg.description ?? "").join(" ");
      if (/PropertyBinding|THREE\.Animation/.test(text)) warnings.push(text);
    }
  });
  const cdp = (method, params = {}) => {
    const id = ++nextId;
    return new Promise((resolve, reject) => { pending.set(id, { resolve, reject }); ws.send(JSON.stringify({ id, method, params })); });
  };
  const evaluate = async (expression) => {
    const result = await cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
    return result.result.value;
  };
  const waitFor = async (expression, description) => {
    const deadline = Date.now() + 35000;
    while (Date.now() < deadline) {
      if (await evaluate(expression)) return;
      await delay(150);
    }
    throw new Error(`Timeout: ${description}`);
  };
  const screenshot = async (name) => {
    // Wait for the sampled pose to reach the canvas, not just the scene graph.
    await evaluate("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))");
    const shot = await cdp("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
    await writeFile(path.join(artifacts, name), Buffer.from(shot.data, "base64"));
  };
  const debug = () => evaluate("window.__usagiDebug.getDebugState()");
  const sample = (name, time) => evaluate(`window.__usagiDebug.debugSampleClip(${JSON.stringify(name)}, ${time})`);
  await cdp("Page.enable");
  await cdp("Runtime.enable");
  await cdp("DOM.enable");
  await cdp("Emulation.setDeviceMetricsOverride", { width: 200, height: 324, deviceScaleFactor: 1, mobile: false });
  await cdp("Page.navigate", { url: process.env.APP_URL ?? "http://127.0.0.1:1420/" });
  await waitFor("window.__usagiDebug?.getDebugState().hasModel === true", "GLB model");
  // This suite drives the scene directly; freeze the mock so its baseline
  // watcher cannot re-assert Idle between a forced Sleep and the sample.
  await evaluate("window.__usagiAwareness?.stopTicking?.(); if (window.__usagiBehaviorDirector) window.__usagiBehaviorDirector.observe = () => {}; true");
  state.initial = await debug();
  record("GLB uses mixer", state.initial.animation.driver === "mixer", state.initial.animation);
  record("five named clips", ["Idle", "Blink", "EarWiggle", "Happy", "Sleep"].every((name) => state.initial.animation.clips.some((clip) => clip.name === name && clip.duration > 0)), state.initial.animation.clips);
  record("all tracks bind", state.initial.animation.bindingErrors.length === 0, state.initial.animation.bindingErrors);
  const a = await sample("Idle", 0.15);
  const b = await sample("Idle", 1.2);
  record("Idle moves actual bones", JSON.stringify(a.animation.boneQuaternions) !== JSON.stringify(b.animation.boneQuaternions), { a: a.animation.boneQuaternions, b: b.animation.boneQuaternions });
  await screenshot("idle.png");
  const open = await sample("Blink", 0);
  const closed = await sample("Blink", 0.1);
  record("Blink moves both eye morphs", closed.morphWeights["Eye_L.blink"] > 0.8 && closed.morphWeights["Eye_R.blink"] > 0.8 && open.morphWeights["Eye_L.blink"] < 0.1, closed.morphWeights);
  await screenshot("blink.png");
  const earA = await sample("EarWiggle", 0.1);
  const earB = await sample("EarWiggle", 0.5);
  record("EarWiggle moves ear bones", JSON.stringify(earA.earRotations) !== JSON.stringify(earB.earRotations), { a: earA.earRotations, b: earB.earRotations });
  await screenshot("ear-wiggle.png");
  state.happy = await sample("Happy", 0.5);
  record("Happy drives face", state.happy.morphWeights["Eye_L.happy"] > 0.5, state.happy.morphWeights);
  await screenshot("happy.png");
  state.sleep = await sample("Sleep", 0.8);
  record("Sleep drives sleepy face", state.sleep.morphWeights["Eye_L.sleepy"] > 0.5, state.sleep.morphWeights);
  record("Sleep changes root pose", JSON.stringify(state.sleep.animation.boneQuaternions.UsagiRoot) !== JSON.stringify(a.animation.boneQuaternions.UsagiRoot), state.sleep.animation.boneQuaternions.UsagiRoot);
  await screenshot("sleep.png");
  state.framing = {};
  for (const [clip, times] of [["Happy", [0, 0.15, 0.35, 0.5, 0.75, 1.1, 1.39]], ["Sleep", [0, 0.8, 2, 3.9]]]) {
    const projections = [];
    for (const time of times) {
      await sample(clip, time);
      projections.push({ time, bounds: await evaluate("window.__usagiDebug.debugGetProjectedBounds()") });
    }
    state.framing[clip] = projections;
    record(`${clip} skinned bounds stay inside mini safe frame`, projections.every(({ bounds }) => bounds && bounds.left >= 8 && bounds.right <= 192 && bounds.top >= 32 && bounds.bottom <= 263), projections);
  }
  await evaluate("window.__usagiDebug.debugResumeAnimation(); window.__usagiDebug.setMode('sleepy')");
  await waitFor("window.__usagiDebug.getDebugState().animation.currentClip === 'Sleep'", "sleep mode");
  await evaluate("window.__usagiDebug.setMode('idle'); window.__usagiDebug.playHappy()");
  await waitFor("window.__usagiDebug.getDebugState().animation.currentClip === 'Happy'", "happy begins");
  await waitFor("window.__usagiDebug.getDebugState().animation.currentClip === 'Idle'", "happy returns to idle");
  record("Happy returns to Idle", true);
  await evaluate("window.__usagiDebug.debugHoldExpressions(true); window.__usagiDebug.debugSetExpression('blink', 1)");
  await delay(350);
  state.held = await debug();
  record("expression hold survives animation frames", state.held.morphWeights["Eye_L.blink"] > 0.9, state.held.morphWeights);
  await evaluate("window.__usagiDebug.debugSetExpression('blink', 0); window.__usagiDebug.debugHoldExpressions(false); window.__usagiDebug.playSurprised()");
  await waitFor("window.__usagiDebug.getDebugState().morphWeights['Eye_L.surprised'] > .9", "surprised expression");
  record("surprised remains functional", true);
  await evaluate("window.__usagiDebug.setSpeaking(true)");
  await waitFor("window.__usagiDebug.getDebugState().morphWeights['Mouth.aa'] > .19", "actual speaking mouth");
  record("speaking drives actual mouth morph", (await debug()).morphWeights["Mouth.aa"] > 0.19);
  const heldMouth = await evaluate("window.__usagiDebug.debugHoldExpressions(true); window.__usagiDebug.getDebugState().morphWeights['Mouth.aa']");
  await evaluate("window.__usagiDebug.setSpeaking(false); window.__usagiDebug.setMode('sleepy')");
  await delay(350);
  record("speaking stop and mode changes respect hold", (await debug()).morphWeights["Mouth.aa"] === heldMouth, heldMouth);
  await evaluate("window.__usagiDebug.debugHoldExpressions(false)");
  await waitFor("window.__usagiDebug.getDebugState().morphWeights['Mouth.aa'] === 0", "speaking mouth resets");
  record("speaking resets after hold release", true);
  await waitFor("window.__usagiDebug.getDebugState().morphWeights['Eye_L.sleepy'] > .5", "Sleep face after hold release");
  const heldSleep = await evaluate("window.__usagiDebug.debugHoldExpressions(true); window.__usagiDebug.getDebugState().morphWeights['Eye_L.sleepy']");
  record("hold preserves displayed mixer face", heldSleep > 0.5, heldSleep);
  await evaluate("window.__usagiDebug.debugHoldExpressions(false); window.__usagiDebug.setMode('idle')");
  record("mini viewport unchanged", await evaluate("innerWidth === 200 && innerHeight === 324"));
  const shot = await cdp("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  await writeFile(path.join(artifacts, "mini-200x324.png"), Buffer.from(shot.data, "base64"));

  const doc = await cdp("DOM.getDocument", { depth: -1 });
  const input = await cdp("DOM.querySelector", { nodeId: doc.root.nodeId, selector: "input.file-input" });
  await cdp("DOM.setFileInputFiles", { nodeId: input.nodeId, files: [path.resolve(here, "../public/models/usagi.vrm")] });
  await waitFor("window.__usagiDebug.getDebugState().format === 'vrm'", "VRM import");
  state.vrm = await debug();
  record("VRM never receives raw-bone mixer", state.vrm.animation.driver === "vrm-procedural" && state.vrm.animation.activeActions.length === 0 && state.vrm.vrm.springJoints === 4, state.vrm.animation);
  await evaluate("window.__usagiDebug.setSpeaking(true)");
  await waitFor("window.__usagiDebug.getDebugState().morphWeights['Mouth.aa'] > .19", "VRM actual speaking mouth");
  record("VRM speaking survives expression manager", true);
  await evaluate("window.__usagiDebug.setSpeaking(false)");
  await waitFor("window.__usagiDebug.getDebugState().morphWeights['Mouth.aa'] === 0", "VRM mouth resets");
  await cdp("DOM.setFileInputFiles", { nodeId: input.nodeId, files: [path.resolve(here, "../public/models/usagi.glb")] });
  await waitFor("window.__usagiDebug.getDebugState().animation.driver === 'mixer'", "GLB reimport");
  state.reimport = await debug();
  record("reimport creates fresh mixer", state.reimport.animation.generation > state.initial.animation.generation, state.reimport.animation.generation);
  record("no PropertyBinding warnings", warnings.length === 0, warnings);
  record("no runtime exceptions", errors.length === 0, errors);
  await mkdir(artifacts, { recursive: true });
  await writeFile(path.join(artifacts, "results.json"), JSON.stringify({ passed: true, checks, state }, null, 2));
  console.log(JSON.stringify({ passed: true, checks: checks.length, artifacts }, null, 2));
} catch (error) {
  await mkdir(artifacts, { recursive: true });
  await writeFile(path.join(artifacts, "results.json"), JSON.stringify({ passed: false, error: String(error), checks, state, errors, warnings }, null, 2));
  console.error(error);
  process.exitCode = 1;
} finally {
  ws?.close();
  browser.kill();
}
