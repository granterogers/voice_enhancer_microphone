// Generates the site's raster assets from SVG/HTML with headless Chromium:
// the Open Graph card (og.png, 1200×630), PNG icons, and copies the app screenshots.
// Usage: node scripts/assets.mjs   (run from site/)
import { chromium } from "playwright";
import { copyFileSync, existsSync, mkdirSync, readFileSync } from "node:fs";

const pub = new URL("../public/", import.meta.url);
const icon = readFileSync(new URL("favicon.svg", pub), "utf8");
const browser = await chromium.launch();
const page = await browser.newPage();

for (const [name, size] of [
  ["apple-touch-icon.png", 180],
  ["icon-192.png", 192],
  ["icon-512.png", 512],
]) {
  await page.setViewportSize({ width: size, height: size });
  await page.setContent(
    `<style>html,body{margin:0;background:#0b0d12}svg{display:block;width:${size}px;height:${size}px}</style>${icon}`,
  );
  await page.screenshot({ path: new URL(name, pub).pathname, omitBackground: false });
}

await page.setViewportSize({ width: 1200, height: 630 });
await page.setContent(`<!doctype html><html><head><style>
  html,body{margin:0;width:1200px;height:630px;overflow:hidden;background:#0b0d12;
    font-family:"Inter Variable","Inter","Segoe UI",system-ui,sans-serif;color:#e8eaf0}
  .bg{position:absolute;inset:0;background:
    radial-gradient(55% 70% at 15% 0%,rgba(61,219,184,.22),transparent 70%),
    radial-gradient(50% 70% at 95% 15%,rgba(91,140,255,.22),transparent 70%)}
  .orb{position:absolute;right:110px;top:165px;width:300px;height:300px;border-radius:50%;
    background:radial-gradient(circle at 36% 32%,rgba(255,255,255,.35),transparent 55%),
    linear-gradient(135deg,#3ddbb8,#5b8cff);
    box-shadow:0 0 120px 20px rgba(61,219,184,.35),0 0 0 14px rgba(61,219,184,.08)}
  .t{position:absolute;left:84px;top:150px;width:640px}
  .brand{font-size:30px;font-weight:650;color:#3ddbb8;letter-spacing:-.01em;margin-bottom:22px}
  h1{margin:0;font-size:74px;line-height:1.02;letter-spacing:-.04em;font-weight:700}
  p{margin:26px 0 0;font-size:28px;color:#a3a9b8}
</style></head><body><div class="bg"></div><div class="orb"></div>
<div class="t"><div class="brand">Resona</div><h1>Studio voice on every call.</h1>
<p>AI noise removal · auto-mute · broadcast voice. Free for Windows 11.</p></div></body></html>`);
await page.screenshot({ path: new URL("og.png", pub).pathname });
await browser.close();

// App screenshots from the Playwright e2e run (app/screenshots), if present.
const shots = new URL("../../app/screenshots/", import.meta.url);
const dest = new URL("screenshots/", pub);
mkdirSync(dest, { recursive: true });
for (const f of ["simple-open.png", "advanced.png"]) {
  if (existsSync(new URL(f, shots))) copyFileSync(new URL(f, shots), new URL(f, dest));
}
console.log("site assets written");
