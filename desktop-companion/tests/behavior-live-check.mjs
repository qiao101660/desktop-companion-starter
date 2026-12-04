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

  const allPass = checks.every((item) => item.ok);
  await writeFile(
    path.join(artifacts, "behavior-live-check.json"),
    JSON.stringify({ date: "2026-12-04", allPass, checks }, null, 2)
  );
  console.log(allPass ? "BEHAVIOR_LIVE_OK" : "BEHAVIOR_LIVE_FAILED");
} finally {
  await browser.close();
}
