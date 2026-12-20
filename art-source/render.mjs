import { createServer } from "node:http";
import { copyFile, readFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { chromium } from "playwright-core";

const root = process.cwd();
const types = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".png": "image/png",
  ".jpg": "image/jpeg",
};

const server = createServer(async (request, response) => {
  try {
    const cleanPath = normalize(decodeURIComponent(request.url.split("?")[0])).replace(/^([/\\])+/, "");
    const fileName = cleanPath === "" ? "index.html" : cleanPath;
    const filePath = join(root, fileName);
    const data = await readFile(filePath);
    response.writeHead(200, { "Content-Type": types[extname(filePath)] ?? "application/octet-stream" });
    response.end(data);
  } catch {
    response.writeHead(404);
    response.end("Not found");
  }
});

await new Promise((resolve) => server.listen(4173, "127.0.0.1", resolve));

const browser = await chromium.launch({
  executablePath:
    process.env.EDGE_PATH ??
    "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
  headless: true,
  args: [
    "--use-angle=swiftshader",
    "--enable-webgl",
    "--ignore-gpu-blocklist",
    "--disable-web-security",
    "--force-device-scale-factor=1",
  ],
});

const page = await browser.newPage({
  viewport: { width: 2560, height: 1440 },
  deviceScaleFactor: 1,
});
page.setDefaultTimeout(120000);

page.on("console", (message) => {
  if (message.type() === "warning" || message.type() === "error") {
    const text = message.text();
    if (!text.includes("Unknown color") && !text.includes("GL Driver Message") && !text.includes("404")) {
      console.log(`[browser:${message.type()}] ${text}`);
    }
    return;
  }
  console.log(`[browser:${message.type()}] ${message.text()}`);
});
page.on("pageerror", (error) => console.error(`[pageerror] ${error.message}`));

await page.goto("http://127.0.0.1:4173/", { waitUntil: "networkidle" });
await page.waitForFunction(() => window.__SCENE_READY__ === true, null, { timeout: 180000 });
await page.waitForTimeout(900);

const renders = [
  ["hero", "aetheris-hero.png"],
  ["card", "aetheris-card.png"],
  ["frost", "frostridge-aurora.png"],
  ["frost-card", "frostridge-card.png"],
  ["redrock", "redrock-canyon.png"],
  ["redrock-card", "redrock-card.png"],
];
const requested = process.env.ART_MODE;
for (const [mode, fileName] of renders) {
  if (requested && requested !== "all" && requested !== mode) continue;
  await page.evaluate((nextMode) => window.setArtMode?.(nextMode, true), mode);
  await page.waitForTimeout(700);
  await page.screenshot({ path: join(root, fileName), type: "png", timeout: 120000 });
  console.log(`captured ${fileName}`);
}
await copyFile(join(root, "aetheris-hero.png"), join(root, "aetheris-valley-4k.png"));

await browser.close();
server.close();
console.log("Rendered local voxel artwork.");
