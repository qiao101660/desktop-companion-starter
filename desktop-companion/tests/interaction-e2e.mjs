// V0.3 acceptance: hit regions, gestures, region reactions and the debug panel.
//
// Usage: node tests/interaction-e2e.mjs
// Requires `npm run dev` on http://127.0.0.1:1420.
//
// Everything here drives real CDP mouse input so the events travel the same path
// a user's pointer does: canvas pointerdown → recogniser → scene action.
import { writeFile, mkdir } from "node:fs/promises";
import path from "node:path";
import process from "node:process";
import { launchPreview, wait } from "./lib/browser.mjs";

const artifacts = path.resolve("tests", "artifacts", "v03");
await mkdir(artifacts, { recursive: true });

const browser = await launchPreview({ debugPort: 9425, artifacts });
const checks = [];
const record = (name, ok, detail) => {
  checks.push({ name, ok, detail });
  console.log(`${ok ? "PASS" : "FAIL"}  ${name}  ${ok ? "" : JSON.stringify(detail)}`);
};

const state = () =>
  browser.evaluate("window.__usagiDebug.getInteractionState()");

const gesture = async () => (await state()).gesture;
const history = async () => (await state()).history;
const gestureCount = async () => (await state()).gestureCount;

/**
 * Gestures emitted since `countBefore` was sampled. The scene keeps a ring of
 * the last 40 gestures, so every assertion has to be scoped to its own press
 * or it will see the previous test case's events.
 */
const since = async (countBefore) => {
  const [list, now] = await Promise.all([history(), gestureCount()]);
  return list.slice(0, Math.max(0, now - countBefore));
};

const press = (x, y) =>
  browser.cdp("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x,
    y,
    button: "left",
    buttons: 1,
    clickCount: 1
  });

const release = (x, y) =>
  browser.cdp("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x,
    y,
    button: "left",
    buttons: 0,
    clickCount: 1
  });

const move = (x, y) =>
  browser.cdp("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x,
    y,
    button: "left",
    buttons: 1
  });

async function click(x, y, holdMs = 0) {
  await press(x, y);
  if (holdMs) await wait(holdMs);
  await release(x, y);
}

try {
  await browser.waitFor(
    "document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')",
    "GLB 加载完成"
  );
  await browser.waitFor("window.__usagiDebug.getInteractionState().ready === true", "命中区域就绪");

  // Let the load-time happy reaction finish. A gesture that lands while it is
  // still playing competes with it for the eye morphs, which makes the later
  // "double tap shows surprise" assertion read a weight that is climbing from a
  // different starting point — a timing dependency, not a behaviour difference.
  await wait(1800);

  const regions = (await state()).regions;
  const active = regions.filter((item) => item.active);

  // 1. every region built a proxy cluster
  record("10 个命中区域全部构建", active.length === 10, {
    active: active.length,
    inactive: regions.filter((item) => !item.active).map((item) => item.region)
  });
  record(
    "耳朵按骨骼链构建（3 段 + 延长段）",
    regions.find((item) => item.region === "LeftEar")?.proxies === 4,
    regions.find((item) => item.region === "LeftEar")
  );

  // 2. clicking each region centre reports that region back
  // Coordinates are re-sampled per click: the character is animated, and a
  // reaction from the previous click (Happy is a jump) moves it by ~15 px, which
  // is enough to miss a foot proxy built from a stale screenshot.
  const missPicks = [];
  for (const region of active) {
    await browser.evaluate("window.__usagiDebug.resetInteraction()");
    await wait(180);
    const fresh = (await state()).regions.find((item) => item.region === region.region);
    const [x, y] = fresh.screen;
    await click(x, y);
    await wait(60);
    const event = await gesture();
    if (event?.region !== region.region) {
      missPicks.push({ expected: region.region, got: event?.region ?? null, at: [x, y] });
    }
  }
  record("点击各区域中心识别正确", missPicks.length === 0, missPicks);

  // 3. transparent pixels are inert, including next to the silhouette
  await browser.evaluate("window.__usagiDebug.resetInteraction()");
  const before = await state();
  const inertSamples = [
    [10, 300],
    [410, 300],
    [10, 620],
    [210, 40]
  ];
  for (const [x, y] of inertSamples) {
    await click(x, y);
    await wait(40);
  }
  const afterInert = await state();
  record(
    "透明区域点击不触发任何动作",
    afterInert.gestureCount === before.gestureCount,
    { before: before.gestureCount, after: afterInert.gestureCount, samples: inertSamples }
  );

  // 4. double click → doubleTap (and it must not also be reported as a single tap)
  const head = active.find((item) => item.region === "Head").screen;
  await browser.evaluate("window.__usagiDebug.resetInteraction()");
  let mark = await gestureCount();
  await click(head[0], head[1]);
  await wait(70);
  await click(head[0], head[1]);
  await wait(60);
  const historyAfterDouble = await since(mark);
  const doubleTap = historyAfterDouble.find((item) => item.type === "doubleTap");
  record("双击识别为 doubleTap", Boolean(doubleTap), historyAfterDouble.slice(0, 4));
  // The surprise window is 0.9 s and the morph is spring-damped, so read the
  // peak rather than one instant: sampling once after a fixed 60 ms delay made
  // this assertion depend on how fast the renderer happened to be that run.
  const surprisedPeak = Number(
    await browser.evaluate(`(async () => {
      let peak = 0;
      for (let i = 0; i < 12; i += 1) {
        const w = window.__usagiDebug.getDebugState().morphWeights["Eye_L.surprised"] ?? 0;
        if (w > peak) peak = w;
        await new Promise((resolve) => setTimeout(resolve, 40));
      }
      return peak.toFixed(3);
    })()`)
  );
  record("双击同时触发惊讶表情", surprisedPeak > 0.9, { peak: surprisedPeak });

  // 5. hold → holdStart on the timer, holdEnd on release
  await browser.evaluate("window.__usagiDebug.resetInteraction()");
  mark = await gestureCount();
  await press(head[0], head[1]);
  await wait(720);
  const duringHold = await state();
  await release(head[0], head[1]);
  await wait(60);
  const afterHold = await since(mark);
  record("按住 720ms 触发 holdStart", Boolean(afterHold.find((e) => e.type === "holdStart")), {
    holding: duringHold.live?.holding,
    history: afterHold.slice(0, 3)
  });
  record("松手触发 holdEnd", Boolean(afterHold.find((e) => e.type === "holdEnd")), afterHold.slice(0, 3));

  // 6. petting: horizontal rubbing must emit "pet" and must never start a drag
  await browser.evaluate("window.__usagiDebug.resetInteraction()");
  mark = await gestureCount();
  await press(head[0], head[1]);
  const petPath = [-18, 18, -18, 18, -18, 18];
  let cursorX = head[0];
  for (const step of petPath) {
    cursorX += step;
    await move(cursorX, head[1]);
    await wait(35);
  }
  await release(cursorX, head[1]);
  await wait(60);
  const petHistory = await since(mark);
  record("抚摸（左右来回）识别为 pet", Boolean(petHistory.find((e) => e.type === "pet")), {
    history: petHistory.slice(0, 6)
  });
  record("抚摸过程不会误判为拖拽", !petHistory.some((e) => e.type === "dragStart"), {
    types: petHistory.map((e) => e.type)
  });
  await browser.screenshot("v03-pet.png");

  // 7. dragging: straight-line travel becomes a window drag and then a release
  await browser.evaluate("window.__usagiDebug.resetInteraction()");
  await wait(120);
  const dragHead = (await state()).regions.find((item) => item.region === "Head").screen;
  mark = await gestureCount();
  await press(dragHead[0], dragHead[1]);
  for (let step = 1; step <= 4; step++) {
    await move(dragHead[0] + step * 14, dragHead[1]);
    await wait(25);
  }
  await wait(60);
  const duringDrag = await state();
  await release(dragHead[0] + 56, dragHead[1]);
  await wait(80);
  const dragHistory = await since(mark);
  record("直线拖拽识别为 dragStart", Boolean(dragHistory.find((e) => e.type === "dragStart")), {
    dragging: duringDrag.live?.dragging,
    history: dragHistory.slice(0, 4)
  });
  record("拖拽松手触发 dragEnd", Boolean(dragHistory.find((e) => e.type === "dragEnd")), {
    history: dragHistory.slice(0, 4)
  });
  record("拖拽过程不会误判为抚摸", !dragHistory.some((e) => e.type === "pet"), {
    types: dragHistory.map((e) => e.type)
  });

  // 8. left / right ears are driven independently
  await browser.evaluate("window.__usagiDebug.resetInteraction()");
  await browser.evaluate("window.__usagiDebug.debugRunAction('touchLeftEar')");
  await wait(60);
  const leftOnly = await state();
  await browser.evaluate("window.__usagiDebug.resetInteraction()");
  await browser.evaluate("window.__usagiDebug.debugRunAction('touchRightEar')");
  await wait(60);
  const rightOnly = await state();
  record(
    "左右耳独立受控",
    leftOnly.earImpulse.L > 0.05 &&
      leftOnly.earImpulse.R === 0 &&
      rightOnly.earImpulse.R !== 0 &&
      rightOnly.earImpulse.L === 0,
    { left: leftOnly.earImpulse, right: rightOnly.earImpulse }
  );

  // 9. no pose residue after a burst of interactions
  await browser.evaluate(`(() => {
    const s = window.__usagiDebug;
    for (let i = 0; i < 6; i++) {
      s.debugRunAction('petHead');
      s.debugRunAction('touchLeftEar');
      s.debugRunAction('touchRightEar');
      s.debugRunAction('pokeLeftCheek');
      s.debugRunAction('touchBelly');
      s.debugRunAction('annoyed');
    }
    s.resetInteraction();
  })()`);
  await wait(320);
  const settled = await state();
  const debugState = await browser.evaluate("window.__usagiDebug.getDebugState()");
  // "Idle", "EarWiggle" and "Blink" are the idle scheduler's own cycle, so any of
  // them means the pet is back on its autonomous loop. What must NOT survive is a
  // reaction clip (Happy), a paused mixer, or a leftover transform offset.
  const idleCycle = ["Idle", "EarWiggle", "Blink"];
  record(
    "连续触发后无姿态残留",
    settled.earImpulse.L === 0 &&
      settled.earImpulse.R === 0 &&
      settled.rootScale.every((value) => Math.abs(value - 1) < 1e-3) &&
      settled.annoyed === false &&
      idleCycle.includes(debugState.animation.currentClip) &&
      debugState.animation.paused === false &&
      !debugState.animation.activeActions.some((action) => action.name === "Happy:body"),
    {
      earImpulse: settled.earImpulse,
      rootScale: settled.rootScale,
      annoyed: settled.annoyed,
      clip: debugState.animation.currentClip,
      paused: debugState.animation.paused,
      actions: debugState.animation.activeActions.map((action) => action.name)
    }
  );

  // 10. the debug panel ships hidden and exposes exactly nine controls
  const panelInitiallyHidden = await browser.evaluate(
    "document.querySelector('.debug-panel') === null"
  );
  await browser.evaluate("document.querySelector('[data-role=\"debug-toggle\"]').click()");
  await wait(90);
  const panel = await browser.evaluate(`(() => {
    const panel = document.querySelector('.debug-panel');
    if (!panel) return null;
    const buttons = [...panel.querySelectorAll('button')].map((b) => b.dataset.action ?? 'close');
    return { count: panel.querySelectorAll('.debug-grid button').length, actions: buttons };
  })()`);
  record("调试面板默认隐藏", panelInitiallyHidden, {});
  record(
    "调试面板提供 9 个控制项",
    panel?.count === 9,
    panel
  );

  // 11. hit-region overlay renders and can be toggled back off
  await browser.evaluate("document.querySelector('[data-action=\"toggleHitRegions\"]').click()");
  await wait(240);
  const overlayOn = await state();
  // Close the panel for the evidence shot: it covers the feet proxies, which are
  // the hardest regions to see and the ones a reviewer should be able to check.
  await browser.evaluate("document.querySelector('.debug-close').click()");
  await wait(140);
  await browser.screenshot("v03-hit-regions.png");

  await browser.evaluate("document.querySelector('[data-role=\"debug-toggle\"]').click()");
  await wait(160);
  await browser.screenshot("v03-debug-panel.png");

  await browser.evaluate("document.querySelector('[data-action=\"toggleHitRegions\"]').click()");
  await wait(120);
  const overlayOff = await state();
  record(
    "命中区域可视化可开关",
    overlayOn.debugVisible === true && overlayOff.debugVisible === false,
    { on: overlayOn.debugVisible, off: overlayOff.debugVisible }
  );

  const failures = checks.filter((item) => !item.ok);
  const report = {
    generatedAt: new Date().toISOString(),
    total: checks.length,
    passed: checks.length - failures.length,
    failed: failures.length,
    checks,
    regions,
    consoleErrors: browser.consoleErrors
  };
  await writeFile(path.join(artifacts, "interaction-report.json"), JSON.stringify(report, null, 2));
  console.log(`\n${report.passed}/${report.total} 通过，${report.failed} 失败`);
  if (browser.consoleErrors.length) {
    console.log("运行期错误：", browser.consoleErrors);
  }
  process.exitCode = failures.length === 0 && browser.consoleErrors.length === 0 ? 0 : 1;
} catch (error) {
  console.error("测试中断：", error);
  process.exitCode = 1;
} finally {
  await browser.close();
}
