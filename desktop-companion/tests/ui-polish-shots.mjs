import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { launchPreview } from "../tests/lib/browser.mjs";
import {
  dataDirFor,
  profileDirFor,
  debugPort,
  startApp,
  stopApp,
  wait
} from "../tests/lib/native-app.mjs";

// Capture the four UI states Day 4.1 has to be judged on, inside the real
// 200×324 Tauri window, plus the six character-linkage steps. Nothing here
// asserts; it produces the images and the JSON the review reads.
const artifacts = path.resolve(process.cwd(), "tests", "artifacts", "v04-1");
await mkdir(artifacts, { recursive: true });

// One launch only, and a *visible* one: `--headless` calls `visible(false)`,
// which makes the compositor stop producing frames and every screenshot come
// back blank. The window still does not float on top of other apps unless the
// flag is absent, so it lives quietly in the top-left corner for the duration.
const dataDir = dataDirFor("ui-shots");
const profileDir = profileDirFor("ui-shots");
const child = await startApp({ dataDir, profileDir, port: debugPort, headless: false });
console.log("app ready");

const b = await launchPreview({ attach: true, debugPort, artifacts });
await b.waitFor("!!document.querySelector('.companion-shell')", "应用挂载", 30000);
await wait(2600);

const shots = [];
const shot = async (name, note) => {
  const file = await b.screenshot(name);
  shots.push({ name, note, file });
  console.log("shot", name, "-", note);
};

const call = (method, ...args) =>
  b.evaluate(
    `(async () => JSON.stringify(await window.__usagiAwarenessDebug.client.${method}(${args
      .map((a) => JSON.stringify(a))
      .join(",")})))()`
  ).then(JSON.parse);

// Measure the character's own bounding box so "ears/head/face not clipped" is a
// number rather than an impression.
const characterBox = () =>
  b.evaluate(
    `(() => {
      const el = document.querySelector('canvas') || document.querySelector('.character');
      if (!el) return null;
      const r = el.getBoundingClientRect();
      const win = { w: window.innerWidth, h: window.innerHeight };
      return JSON.stringify({
        canvas: { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) },
        window: win,
        clipped: {
          top: r.y < 0,
          bottom: r.bottom > win.h,
          left: r.x < 0,
          right: r.right > win.w
        }
      });
    })()`
  ).then(JSON.parse);

// --- 1. default pet mode ----------------------------------------------------
await shot("ui-01-default-pet.png", "默认宠物模式：完整角色，无面板遮挡");
const boxDefault = await characterBox();

// --- 2. panel expanded ------------------------------------------------------
await b.evaluate(
  `(() => { const t = document.querySelector('[data-role="study-toggle"]'); t && t.click(); return true; })()`
);
await b.waitFor(`!!document.querySelector('[data-panel="study"]')`, "面板展开", 8000);
await wait(700);
await shot("ui-02-panel-open.png", "点学习图标展开面板");
const dash = await b.evaluate(
  `JSON.stringify({
     state: document.querySelector('[data-role="timer-state"]')?.textContent?.trim(),
     today: document.querySelector('[data-role="today-total"]')?.textContent?.trim(),
     rounds: document.querySelector('[data-role="rounds"]')?.textContent?.trim(),
     primaryAction: document.querySelector('.study-primary-action')?.textContent?.replace(/\\s+/g, ' ').trim()
          ?? document.querySelector('[data-action="start"]')?.textContent?.trim()
   })`
).then(JSON.parse);

// --- 3. panel closed restores the full character ----------------------------
await b.evaluate(
  `(() => { const t = document.querySelector('[data-role="study-toggle"]'); t && t.click(); return true; })()`
);
await wait(700);
await shot("ui-03-panel-closed.png", "面板关闭后恢复完整角色");
const boxClosed = await characterBox();

// --- 4. settings page -------------------------------------------------------
await b.evaluate(
  `(() => { const t = document.querySelector('[data-role="study-toggle"]'); t && t.click(); return true; })()`
);
await b.waitFor(`!!document.querySelector('[data-panel="study"]')`, "面板再次展开", 8000);
await b.evaluate(
  `(() => { const s = document.querySelector('[data-action="open-settings"]'); s && s.click(); return true; })()`
);
await wait(800);
await shot("ui-04-settings.png", "独立设置页");
const settingsFit = await b.evaluate(
  `(() => {
     const drawer = document.querySelector('.study-drawer');
     const save = document.querySelector('.settings-actions');
     const r = drawer?.getBoundingClientRect();
     const s = save?.getBoundingClientRect();
     return JSON.stringify({
       drawer: r ? { top: Math.round(r.top), bottom: Math.round(r.bottom) } : null,
       saveVisible: !!(s && s.bottom <= window.innerHeight && s.top >= 0),
       toggles: document.querySelectorAll('input[type="checkbox"]').length
     });
   })()`
).then(JSON.parse);

// --- 5-10. character linkage ------------------------------------------------
// Back to the pet view, then walk the six states and record which animation
// mode the character reports at each step.
await b.evaluate(
  `(() => { const back = document.querySelector('[data-action="close-settings"]'); back && back.click(); return true; })()`
);
await wait(500);
await b.evaluate(
  `(() => { const t = document.querySelector('[data-role="study-toggle"]'); t && t.click(); return true; })()`
);
await wait(600);

// AvatarStage registers `window.__usagiDebug` (the UsagiScene instance) in dev
// builds. Two separate channels have to be read, because the two linkage
// requirements use two different existing mechanisms:
//
//   mode         what `setMode` last stored — "idle" / "sleepy" / "listening"
//   currentClip  which skeleton clip is playing — "Idle" / "Sleep" / "Happy"
//
// "开心摇耳" is `playHappy()`, which plays Happy *without* touching `mode` (it
// is the same entry point a head pat uses, and a pat must not change the
// standing mode). Asserting `mode === "happy"` would therefore never pass, so
// the happy steps assert on `currentClip` and the rest steps on `mode`.
const readState = () =>
  b.evaluate(
    `(() => {
       const scene = window.__usagiDebug;
       if (!scene) return JSON.stringify({ mode: "unknown", clip: "unknown" });
       const s = typeof scene.getDebugState === "function" ? scene.getDebugState() : null;
       return JSON.stringify({
         mode: s ? s.mode : (typeof scene.getMode === "function" ? scene.getMode() : "unknown"),
         clip: s?.animation?.currentClip ?? "unknown"
       });
     })()`
  ).then(JSON.parse);

const linkage = [];
// `field` says which channel the expectation is about: "mode" for setMode
// states, "clip" for the Happy celebration.
const record = async (step, field, expect, note) => {
  const state = await readState();
  const actual = field === "clip" ? state.clip : state.mode;
  linkage.push({ step, field, expect, actual, mode: state.mode, clip: state.clip, note, ok: actual === expect });
  console.log(`linkage ${step}: ${field}=${actual} (expect ${expect}) mode=${state.mode} clip=${state.clip}`);
};

// A command takes effect on the sampler's next tick, not on the IPC reply.
// `send()` only queues the command, and the reply carries the snapshot taken
// *before* it — so polling a fixed delay after `acceptBreak()` reads whatever
// state was current then, which is why this run first saw "idle" and then saw
// "sleepy" at the next step. Wait for the condition instead, with a deadline.
const waitFor = async (field, expect, timeout = 6000) => {
  const deadline = Date.now() + timeout;
  let state = await readState();
  while (Date.now() < deadline) {
    if ((field === "clip" ? state.clip : state.mode) === expect) return state;
    await wait(120);
    state = await readState();
  }
  return state;
};

// Wait for the classifier before starting, so StartRound is not immediately
// paused by the next sample.
for (let i = 0; i < 30; i++) {
  const s = (await call("getSnapshot")).scene;
  if (s.scene === "study") break;
  await wait(600);
}

await record("StartRound 前", "mode", "idle", "安静待机");
await call("startRound");
// Happy lasts 1.4 s from the moment the command is applied, so this is a
// window with a deadline rather than a level that stays put.
await waitFor("clip", "Happy", 3000);
await record("StartRound 后", "clip", "Happy", "开心摇耳（复用 Happy 片段）");
await shot("ui-05-round-started.png", "StartRound → 开心摇耳");

await waitFor("clip", "Idle", 6000);
await record("Running 稳定后", "clip", "Idle", "安静待机");

await b.evaluate(
  `(async () => JSON.stringify(await window.__TAURI_INTERNALS__.invoke("awareness_debug_force_break_due")))()`
);
await waitFor("clip", "Happy", 6000);
await record("BreakDue", "clip", "Happy", "提醒时 Happy");
await shot("ui-06-break-due.png", "BreakDue → Happy");

await call("acceptBreak");
await waitFor("mode", "sleepy", 8000);
await record("OnBreak", "mode", "sleepy", "休息动作（Sleep 片段）");
await shot("ui-07-on-break.png", "OnBreak → 休息动作");

await call("skipBreak");
await waitFor("mode", "idle", 8000);
await record("BreakFinished 后", "mode", "idle", "唤醒反馈后回待机");

const snap = await call("getSnapshot");
await call("finishRound", snap.timer.roundId);
await waitFor("clip", "Idle", 8000);
await record("FinishRound 后", "clip", "Idle", "恢复待机");

// The dashboard was first read before any round existed, so "0 秒 / 已完成 0 次"
// there only proves the empty state renders. Re-open the panel now that two
// rounds have been recorded and read the same three fields again — that is what
// "今日累计 / 当前轮次 / 主要操作 on the first screen" actually means.
await b.evaluate(
  `(() => { const t = document.querySelector('[data-role="study-toggle"]'); t && t.click(); return true; })()`
);
await b.waitFor(`!!document.querySelector('[data-panel="study"]')`, "面板再次展开（有数据）", 8000);
await wait(900);
await shot("ui-08-dashboard-with-data.png", "两个轮次后：今日累计 / 当前轮次 / 主要操作");
const dashAfter = await b.evaluate(
  `JSON.stringify({
     state: document.querySelector('[data-role="timer-state"]')?.textContent?.trim(),
     today: document.querySelector('[data-role="today-total"]')?.textContent?.trim(),
     rounds: document.querySelector('[data-role="rounds"]')?.textContent?.trim(),
     primaryAction: document.querySelector('.study-primary-action')?.textContent?.replace(/\\s+/g, ' ').trim()
          ?? document.querySelector('[data-action="start"]')?.textContent?.trim(),
     visibleWithoutScroll: (() => {
       const el = document.querySelector('[data-role="today-total"]');
       const r = el?.getBoundingClientRect();
       return r ? r.top >= 0 && r.bottom <= window.innerHeight : false;
     })()
   })`
).then(JSON.parse);

const report = {
  generatedAt: new Date().toISOString(),
  window: boxDefault?.window,
  character: { default: boxDefault, panelClosed: boxClosed },
  dashboard: { empty: dash, afterRounds: dashAfter },
  settings: settingsFit,
  linkage,
  shots
};
await writeFile(path.join(artifacts, "ui-polish.json"), JSON.stringify(report, null, 2));

console.log("\n=== summary ===");
console.log("window:", JSON.stringify(boxDefault?.window));
console.log("default clipped:", JSON.stringify(boxDefault?.clipped));
console.log("closed clipped:", JSON.stringify(boxClosed?.clipped));
console.log("dashboard(empty):", JSON.stringify(dash));
console.log("dashboard(after):", JSON.stringify(dashAfter));
console.log("settings:", JSON.stringify(settingsFit));
console.log("linkage:", linkage.filter((l) => l.ok).length + "/" + linkage.length);
for (const l of linkage) console.log("  ", l.ok ? "PASS" : "FAIL", l.step, `${l.field}=${l.actual} (expect ${l.expect})`);

await b.close();
await stopApp(child, debugPort);
console.log("UI_SHOTS_DONE");
process.exit(0);
