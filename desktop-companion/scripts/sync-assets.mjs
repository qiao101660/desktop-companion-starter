// Copies the generated Usagi assets into the Vite public folder.
// Usage: npm run assets:sync
import { copyFile, mkdir, stat } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const projectRoot = path.resolve(here, "..");
const assetRoot = path.resolve(projectRoot, "..", "assets", "avatars", "usagi");
const exportDir = path.join(assetRoot, "export");
const publicModels = path.join(projectRoot, "public", "models");

const files = ["usagi.glb", "usagi.vrm"];

await mkdir(publicModels, { recursive: true });

for (const file of files) {
  const source = path.join(exportDir, file);
  try {
    await stat(source);
  } catch {
    console.warn(`[assets:sync] skip missing ${source}`);
    continue;
  }
  const target = path.join(publicModels, file);
  await copyFile(source, target);
  const { size } = await stat(target);
  console.log(`[assets:sync] ${file} -> public/models (${size} bytes)`);
}
