// Day 7 WebView2: both Debug and Release in the normal sandbox.
//
// The app is launched without `--gpu-fallback` and with
// `USAGI_GPU_FALLBACK=0`, so even a diagnostic DevTools port cannot silently
// add `--no-sandbox`. Process command lines are inspected to prove that.
import { execFile, spawn } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { launchPreview, wait } from "./lib/browser.mjs";

const artifacts = path.resolve("tests", "artifacts", "v04-day7");
await mkdir(artifacts, { recursive: true });
const procProbe = path.join("tests", "artifacts", "v04-day6", "proc-probe.ps1");

const run = (file, args) =>
  new Promise((resolve) => {
    execFile(file, args, { timeout: 30000, windowsHide: true }, (_error, stdout) =>
      resolve((stdout ?? "").trim())
    );
  });

async function children(parentPid) {
  const raw = await run("powershell.exe", [
    "-NoProfile",
    "-ExecutionPolicy",
    "Bypass",
    "-File",
    procProbe,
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

function cleanDir(dir) {
  return run("powershell.exe", [
    "-NoProfile",
    "-Command",
    `Remove-Item -LiteralPath ${JSON.stringify(dir)} -Recurse -Force -ErrorAction SilentlyContinue`
  ]);
}

async function measure(kind, exePath, port, expectedUrl) {
  await run("taskkill.exe", ["/F", "/IM", "desktop-companion.exe"]);
  await wait(1000);
  const profileDir = path.join(process.env.TEMP ?? ".", `usagi-d7-stock-${kind}`);
  const dataDir = path.join(process.env.TEMP ?? ".", `usagi-d7-stock-data-${kind}`);
  await cleanDir(profileDir);
  await cleanDir(dataDir);
  const child = spawn(
    exePath,
    [`--profile-dir=${profileDir}`, `--data-dir=${dataDir}`, "--force-scene=study"],
    {
      stdio: "ignore",
      windowsHide: true,
      env: {
        ...process.env,
        USAGI_GPU_FALLBACK: "0",
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`
      }
    }
  );

  const browser = await launchPreview({ attach: true, debugPort: port, width: 200, height: 324, artifacts });
  let report = {
    kind,
    exePath,
    ready: false,
    url: "",
    browserVersion: "",
    pageText: null,
    canvas: null,
    renderer: 0,
    gpu: 0,
    noSandbox: null,
    screenshot: null
  };
  try {
    await browser.waitFor(
      "document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')",
      "stock sandbox model ready",
      60000
    );
    report.ready = true;
    report.pageText = await browser.evaluate(
      "document.querySelector('.status-text')?.textContent ?? null"
    );
    report.canvas = await browser.evaluate(`(() => {
      const canvas = document.querySelector('canvas');
      return canvas ? { width: canvas.width, height: canvas.height } : null;
    })()`);
    const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
    const target = targets.find((entry) => entry.type === "page");
    const version = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
    report.url = target?.url ?? "";
    report.browserVersion = version.Browser ?? "";
    report.screenshot = await browser.screenshot(`stock-sandbox-${kind}-day7.png`);
    const rows = await children(child.pid ?? 0);
    report.renderer = rows.filter((row) => row.type === "renderer").length;
    report.gpu = rows.filter((row) => row.type === "gpu").length;
    report.noSandbox = rows.some((row) => row.noSandbox);
    report.processes = rows.map((row) => ({ pid: row.pid, type: row.type, noSandbox: row.noSandbox }));
    if (!report.url || report.url.startsWith("about:blank")) throw new Error(`url=${report.url}`);
    if (expectedUrl && report.url !== expectedUrl) throw new Error(`url=${report.url}`);
    if (report.renderer < 1) throw new Error("no renderer");
    if (report.gpu < 1) throw new Error("no GPU process");
    if (report.noSandbox) throw new Error("--no-sandbox was present");
  } finally {
    await browser.close();
    await run("taskkill.exe", ["/F", "/IM", "desktop-companion.exe"]);
    await wait(800);
  }
  return report;
}

const debugReport = await measure(
  "debug",
  path.resolve("src-tauri", "target", "debug", "desktop-companion.exe"),
  9560,
  "http://127.0.0.1:1420/"
);
const releaseReport = await measure(
  "release",
  path.resolve("src-tauri", "target", "release", "desktop-companion.exe"),
  9561,
  "http://tauri.localhost/"
);

const report = {
  capturedAt: new Date().toISOString(),
  sandbox: "stock (USAGI_GPU_FALLBACK=0, no --gpu-fallback, no --no-sandbox)",
  debug: debugReport,
  release: releaseReport
};
await writeFile(path.join(artifacts, "stock-sandbox-page-day7.json"), JSON.stringify(report, null, 2));
console.log(JSON.stringify(report, null, 2));
process.exit(
  debugReport.ready && releaseReport.ready && !debugReport.noSandbox && !releaseReport.noSandbox ? 0 : 1
);
