import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { launchPreview, wait } from "./lib/browser.mjs";

const artifacts = path.join("tests", "artifacts", "v04-day5");
await mkdir(artifacts, { recursive: true });
const browser = await launchPreview({
  debugPort: 9475,
  width: 240,
  height: 380,
  artifacts
});

const checks = [];
function check(name, ok, detail = null) {
  checks.push({ name, ok, detail });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` ${JSON.stringify(detail)}` : ""}`);
}

try {
  await browser.waitFor(
    "document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')",
    "model ready",
    30000
  );
  const director = await browser.evaluate("(() => window.__usagiBehaviorDirector?.getScheduler()?.getState?.() ?? null)()");
  check("dev behavior director mounted", Boolean(director), director);
  check("one live scheduler", director?.liveInstances === 1, director);
  check("scheduler started", director?.started === true, director);
  await browser.screenshot("day5-live-idle.png");

  await browser.reload();
  await browser.waitFor(
    "document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')",
    "model ready after reload",
    30000
  );
  const reloaded = await browser.evaluate("(() => window.__usagiBehaviorDirector?.getScheduler()?.getState?.() ?? null)()");
  check("reload recreates exactly one scheduler", reloaded?.liveInstances === 1, reloaded);
  await browser.screenshot("day5-live-after-reload.png");

  // Real GLB morph residue: 10 sleepy -> idle cycles must end clean.
  // Freeze the mock awareness clock so its baseline watcher cannot re-assert
  // Idle between the forced Sleep and the expression sample.
  const frozen = await browser.evaluate(
    "(() => { const client = window.__usagiAwareness; if (!client?.stopTicking) return false; client.stopTicking(); return true; })()"
  );
  check("mock awareness clock frozen for morph sampling", frozen);
  await wait(200);
  await browser.evaluate("(() => { window.__usagiDebug.debugSetAutoBlink(false); return true; })()");
  const readExpressions = `(() => {
    const weights = window.__usagiDebug.getDebugState().morphWeights;
    const read = (mesh, name) => weights[mesh + "." + name] ?? 0;
    return {
      sleepy: Math.max(read("Eye_L", "sleepy"), read("Eye_R", "sleepy"), read("Mouth", "sleepy")),
      blink: Math.max(read("Eye_L", "blink"), read("Eye_R", "blink")),
      happy: Math.max(read("Eye_L", "happy"), read("Eye_R", "happy"), read("Mouth", "happy")),
      surprised: Math.max(read("Eye_L", "surprised"), read("Eye_R", "surprised"), read("Mouth", "surprised")),
      aa: read("Mouth", "aa")
    };
  })()`;
  const cycles = [];
  for (let index = 0; index < 10; index += 1) {
    await browser.evaluate("(() => { window.__usagiDebug.setMode('sleepy'); return true; })()");
    // Sample the peak over the fade-in window; a single read can land on a
    // crossfade frame even though Sleep did apply.
    let asleep = null;
    for (let sample = 0; sample < 8; sample += 1) {
      await wait(120);
      const current = await browser.evaluate(readExpressions);
      if (!asleep || current.sleepy > asleep.sleepy) asleep = current;
      if (current.sleepy >= 0.8) break;
    }
    await browser.evaluate("(() => { window.__usagiDebug.setMode('idle'); return true; })()");
    await wait(600);
    const awake = await browser.evaluate(readExpressions);
    cycles.push({ asleep, awake });
  }
  await browser.evaluate("(() => { window.__usagiDebug.debugSetAutoBlink(true); return true; })()");
  await browser.evaluate(
    "(() => { window.__usagiAwareness?.startTicking?.(); return true; })()"
  );

  const sleepApplied = cycles.every((cycle) => cycle.asleep.sleepy >= 0.8);
  const residueLimit = 0.03;
  const residual = cycles.map((cycle, index) => ({
    cycle: index + 1,
    max: Math.max(
      cycle.awake.sleepy,
      cycle.awake.blink,
      cycle.awake.happy,
      cycle.awake.surprised,
      cycle.awake.aa
    )
  }));
  const noResidue = residual.every((item) => item.max <= residueLimit);
  check("real GLB sleep morph applied", sleepApplied, cycles.map((cycle) => cycle.asleep.sleepy));
  check("real GLB morph returns to rest after 10 sleep cycles", noResidue, {
    residueLimit,
    residual
  });
  await browser.screenshot("day5-live-morph-rest.png");
  await writeFile(
    path.join(artifacts, "morph-residue.json"),
    JSON.stringify({ date: "2026-12-04", sleepApplied, noResidue, cycles }, null, 2)
  );

  const allPass = checks.every((item) => item.ok);
  await writeFile(
    path.join(artifacts, "behavior-live-check.json"),
    JSON.stringify({ date: "2026-12-04", allPass, checks }, null, 2)
  );
  console.log(allPass ? "BEHAVIOR_LIVE_OK" : "BEHAVIOR_LIVE_FAILED");
} finally {
  await browser.close();
}
