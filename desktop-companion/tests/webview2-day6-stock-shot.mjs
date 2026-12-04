import { execFile, spawn } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { launchPreview, wait } from "./lib/browser.mjs";

const artifacts = path.resolve("tests", "artifacts", "v04-day6");
await mkdir(artifacts, { recursive: true });
const procProbe = path.join(artifacts, "proc-probe.ps1");

const run = (file, args) =>
  new Promise((resolve) => {
    execFile(file, args, { timeout: 25000, windowsHide: true }, (_e, stdout) =>
      resolve((stdout ?? "").trim())
    );
  });

async function children(profileDir, parentPid = 0) {
  const raw = await run("powershell.exe", [
    "-NoProfile",
    "-ExecutionPolicy",
    "Bypass",
    "-File",
    procProbe,
    "-Profile",
    profileDir,
    "-ParentPid",
    String(parentPid)
  ]);
  try {
    const parsed = JSON.parse(raw || "[]");
    return Array.isArray(parsed) ? parsed : [parsed];
  } catch {
    return [];
  }
}

async function measure(kind, exePath, port) {
  await run("taskkill.exe", ["/F", "/IM", "desktop-companion.exe"]);
  await wait(900);
  const profileDir = path.join(process.env.TEMP ?? ".", `usagi-d6shot-${kind}`);
  const dataDir = path.join(process.env.TEMP ?? ".", `usagi-d6shot-data-${kind}`);
  await run("powershell.exe", [
    "-NoProfile",
    "-Command",
    `Remove-Item -LiteralPath '${profileDir}' -Recurse -Force -ErrorAction SilentlyContinue`
  ]);
  await run("powershell.exe", [
    "-NoProfile",
    "-Command",
    `Remove-Item -LiteralPath '${dataDir}' -Recurse -Force -ErrorAction SilentlyContinue`
  ]);
  const env = {
    ...process.env,
    USAGI_GPU_FALLBACK: "0",
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`
  };
  const child = spawn(
    exePath,
    [`--profile-dir=${profileDir}`, `--data-dir=${dataDir}`, "--force-scene=study"],
    { stdio: "ignore", windowsHide: true, env }
  );

  const browser = await launchPreview({
    attach: true,
    debugPort: port,
    width: 200,
    height: 324,
    artifacts
  });
  let ready = false;
  let pageText = null;
  let canvas = null;
  let rows = [];
  try {
    await browser.waitFor(
      "document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')",
      "stock sandbox model ready",
      45000
    );
    ready = true;
    pageText = await browser.evaluate("document.querySelector('.status-text')?.textContent ?? null");
    canvas = await browser.evaluate(`(() => {
      const canvas = document.querySelector('canvas');
      return canvas ? { width: canvas.width, height: canvas.height } : null;
    })()`);
    await browser.screenshot(`stock-${kind}-page.png`);
    rows = await children("", child.pid ?? 0);
  } finally {
    await browser.close();
  }
  const report = {
    kind,
    exePath,
    ready,
    pageText,
    canvas,
    renderer: rows.filter((row) => row.type === "renderer").length,
    gpu: rows.filter((row) => row.type === "gpu").length,
    noSandbox: rows.some((row) => row.noSandbox),
    screenshot: path.join(artifacts, `stock-${kind}-page.png`)
  };
  await run("taskkill.exe", ["/F", "/IM", "desktop-companion.exe"]);
  return report;
}

const debugReport = await measure(
  "debug",
  path.resolve("src-tauri", "target", "debug", "desktop-companion.exe"),
  9560
);
const releaseReport = await measure(
  "release",
  path.resolve("src-tauri", "target", "release", "desktop-companion.exe"),
  9561
);

const report = { capturedAt: new Date().toISOString(), debug: debugReport, release: releaseReport };
await writeFile(path.join(artifacts, "stock-sandbox-page.json"), JSON.stringify(report, null, 2));
console.log(JSON.stringify(report, null, 2));
