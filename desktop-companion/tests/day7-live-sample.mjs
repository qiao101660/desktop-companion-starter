// Read-only snapshot of the app that is already running during the Day 7 wall
// clock run. Attaches to the same DevTools port, never writes to the app.
//
//   node tests/day7-live-sample.mjs <port> <label>
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { launchPreview } from "./lib/browser.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const port = Number(process.argv[2] ?? 9481);
const label = process.argv[3] ?? "sample";
const page = await launchPreview({
  attach: true,
  debugPort: port,
  artifacts: path.join(here, "artifacts", "v04-day7")
});
try {
  const value = await page.evaluate(`(async () => {
    const snap = await window.__TAURI_INTERNALS__.invoke("awareness_get_snapshot");
    const director = window.__usagiBehaviorDirector;
    const timeline = director?.getTimeline?.() ?? [];
    const debug = window.__usagiDebug?.getDebugState?.() ?? null;
    const weights = debug?.morphWeights ?? {};
    const peak = (name) =>
      Math.max(0, ...Object.entries(weights)
        .filter(([key]) => key.endsWith("." + name))
        .map(([, value]) => value));
    const kinds = {};
    for (const entry of timeline) {
      if (entry.accepted) kinds[entry.kind] = (kinds[entry.kind] ?? 0) + 1;
    }
    return {
      label: ${JSON.stringify(label)},
      at: new Date().toISOString(),
      scene: snap.scene,
      timer: {
        state: snap.timer.state,
        roundId: snap.timer.roundId,
        focusElapsedMs: snap.timer.focusElapsedMs,
        breakRemainingMs: snap.timer.breakRemainingMs,
        pauseReason: snap.timer.pauseReason
      },
      scheduler: director?.getScheduler?.()?.getState?.() ?? null,
      avatar: debug
        ? {
            mode: debug.mode,
            clip: debug.animation?.currentClip,
            active: debug.animation?.activeActions?.map((action) => action.name),
            sleepy: peak("sleepy"),
            blink: peak("blink"),
            happy: peak("happy"),
            ears: debug.earRotations
          }
        : null,
      timeline: { entries: timeline.length, acceptedKinds: kinds, last: timeline.slice(-5) },
      renderer: (() => {
        const canvas = document.querySelector("canvas");
        return canvas ? { width: canvas.width, height: canvas.height } : null;
      })()
    };
  })()`);
  console.log(JSON.stringify(value, null, 2));
} finally {
  await page.close();
}
