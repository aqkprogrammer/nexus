// Recaptures docs/screenshots from the demo data. Needs Google Chrome and `pnpm dev` running.
// Usage: node scripts/capture.mjs [output-dir]
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const out = process.argv[2] ?? "docs/screenshots";
const profile = mkdtempSync(join(tmpdir(), "nexus-capture-"));
const PORT = 9337;
const chrome = spawn("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", [
  "--headless=new", `--remote-debugging-port=${PORT}`, `--user-data-dir=${profile}`, "--no-first-run", "--hide-scrollbars", "--disable-extensions", "about:blank",
], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
for (let i = 0; i < 80; i += 1) {
  try { await fetch(`http://127.0.0.1:${PORT}/json/version`); break; } catch { await sleep(150); }
}
const target = await (await fetch(`http://127.0.0.1:${PORT}/json/new?about:blank`, { method: "PUT" })).json();
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0;
const pending = new Map();
ws.onmessage = (e) => { const m = JSON.parse(e.data); pending.get(m.id)?.(m); pending.delete(m.id); };
const send = (method, params = {}) => new Promise((ok, no) => {
  id += 1;
  pending.set(id, (m) => (m.error ? no(new Error(m.error.message)) : ok(m.result)));
  ws.send(JSON.stringify({ id, method, params }));
});
const js = async (expression) => {
  const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(`${expression.slice(0, 90)}: ${r.exceptionDetails.exception?.description}`);
  return r.result.value;
};
mkdirSync(out, { recursive: true });
let count = 0;
const shot = async (name) => {
  if (name !== "01-welcome" && (await js(`Boolean(document.querySelector('[aria-label="Welcome to NEXUS"]'))`))) throw new Error(`welcome dialog covers ${name}`);
  const r = await send("Page.captureScreenshot", { format: "webp", quality: 84 });
  writeFileSync(join(out, `${name}.webp`), Buffer.from(r.data, "base64"));
  count += 1;
};
const open = async (query = "") => { await send("Page.navigate", { url: `http://localhost:1420/${query}` }); await sleep(2200); };
const find = (list, label, exact) => `[...document.querySelectorAll(${JSON.stringify(list)})].find((b) => ${exact ? `b.textContent.trim() === ${JSON.stringify(label)}` : `b.textContent.includes(${JSON.stringify(label)})`})`;
const click = async (label, { list = "button", exact = true, wait = 700 } = {}) => { await js(`${find(list, label, exact)}.click()`); await sleep(wait); };
const go = (label) => click(label, { list: "aside nav button", exact: false, wait: 1300 });
const row = (label) => click(label, { list: "main .row-hover", exact: false, wait: 900 });
const tile = async (label) => { await js(`[...document.querySelectorAll('.tile')].find((t) => t.getAttribute('aria-label').startsWith(${JSON.stringify(label)})).click()`); await sleep(1200); };
const close = async () => { await js(`document.querySelector('aside[role=dialog] [aria-label=Close]').click()`); await sleep(600); };
const until = async (expression, ms = 20000) => {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(120)) if (await js(`Boolean(${expression})`)) return;
  throw new Error(`timed out: ${expression}`);
};
const has = (label) => find("button", label, true);
const palette = () => js(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', metaKey: true, bubbles: true }))`);

try {
  await send("Page.enable");
  await send("Emulation.setDeviceMetricsOverride", { width: 1480, height: 940, deviceScaleFactor: 2, mobile: false });
  await send("Emulation.setFocusEmulationEnabled", { enabled: true });

  await open("?fresh");
  await shot("01-welcome");
  await click("Approve Home and Applications", { wait: 1500 });
  await shot("home-start");
  await click("Scan my Mac", { wait: 2600 });
  await shot("home-scanning");
  await until(`document.body.textContent.includes("You can safely free")`);
  await sleep(700);

  await open();
  await click("Switch to Simple", { exact: false, wait: 1500 });
  await shot("home-answer");
  await click("Switch to Pro", { exact: false, wait: 2500 });
  await shot("02-command-center");
  await js(`document.querySelector('main').scrollTo(0, 520)`); await sleep(500); await shot("03-live-metrics");

  await go("Storage Intelligence");
  await click("Scan again", { wait: 2700 }); await shot("05-deep-scan");
  await until(has("Scan again")); await sleep(1600); await shot("06-storage-overview");
  await js(`document.querySelector('.tile').scrollIntoView({ block: 'center' })`); await sleep(900); await shot("07-holographic-map");
  await click("Holographic", { wait: 1500 }); await shot("08-holographic-3d"); await click("Map", { wait: 1100 });
  await tile("Downloads"); await shot("09-map-drilldown");
  await tile("Xcode_16"); await shot("10-item-details"); await close();
  await click("Explorer", { wait: 1100 }); await shot("11-explorer");
  await click("Largest files", { wait: 900 }); await shot("12-largest-files");
  await go("What Changed"); await shot("what-changed");
  await go("Space Hogs"); await shot("13-space-hogs");
  await go("Developer"); await sleep(2800); await shot("developer");
  await js(`document.querySelector('[aria-label="Select build files in platform"]').click()`); await sleep(900); await shot("developer-selected");

  await open("?fresh");
  await click("Approve Home and Applications", { wait: 1200 });
  await click("Switch to Pro", { exact: false, wait: 1200 });
  await go("Storage Intelligence"); await shot("04-storage-ready");
  await go("Smart Cleaner"); await shot("15-cleaner-start");
  await click("Scan System", { wait: 1300 }); await shot("16-cleaner-scanning");
  await until(has("Review cleanup")); await sleep(900); await shot("17-cleaner-results");
  await row("Application caches"); await shot("18-cleaner-inspect");
  await click("Review cleanup", { wait: 1000 }); await shot("19-deletion-preview");
  const hold = `document.querySelector('[role=dialog] footer') && ${find("button", "Hold to", false)}`;
  await js(`(${hold}).dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))`);
  await sleep(600); await shot("20-hold-to-confirm");
  await until(has("Stop after this item")); await sleep(160); await shot("cleanup-running");
  await until(has("Done")); await sleep(600); await shot("21-cleanup-complete");

  await open();
  await go("Duplicate Finder"); await shot("22-duplicates-setup");
  await click("Find duplicates", { wait: 1900 }); await shot("23-duplicates-scanning");
  await until(has("Scan again")); await sleep(800); await shot("24-duplicates-results");
  await row("assets.zip"); await shot("25-duplicates-compare"); await close();
  await go("Optimization Center"); await sleep(600); await shot("14-optimization-center");
  await go("Performance Monitor"); await sleep(1500); await shot("26-performance");
  await js(`document.querySelector('[aria-label=Processes]').scrollIntoView({ block: 'center' })`); await sleep(600); await shot("27-process-manager");
  await row("Figma"); await shot("28-process-details"); await close();
  await go("Battery Intelligence"); await sleep(700); await shot("29-battery");
  await go("Applications"); await shot("30-applications");
  await row("Docker"); await shot("31-app-details"); await close();
  await go("NEXUS AI"); await shot("32-nexus-ai");
  await go("Scan History"); await sleep(700);
  await click("cleaner", { list: "main button[aria-expanded]", exact: false, wait: 900 }); await shot("33-scan-history");
  await go("Settings"); await shot("34-settings");
  await click("Privacy"); await shot("35-settings-privacy");
  await click("Clear history…"); await shot("clear-history-confirm");
  await click("Cancel", { list: "[role=alertdialog] button" });
  await click("Cleanup"); await shot("36-settings-cleanup");
  await click("Notifications"); await shot("settings-alerts");
  await click("Startup"); await shot("settings-menu-bar");
  await palette(); await sleep(600);
  await js(`(() => { const i = document.querySelector('[aria-label="Search"]'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, 'th'); i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(800); await shot("37-command-palette"); await palette(); await sleep(500);

  for (const [theme, file] of [["Daylight", "light"], ["Arctic Blue", "arctic"], ["Cyber Violet", "violet"], ["Obsidian", "obsidian"], ["Holographic", "holographic"]]) {
    await go("Settings"); await click("Appearance"); await click(theme, { list: "main button" });
    await go("Command Center"); await shot(`theme-${file}`);
    if (file === "light") { await go("Storage Intelligence"); await shot("theme-light-storage"); await go("What Changed"); await shot("theme-light-changes"); }
  }
} catch (error) {
  console.error("CAPTURE FAILED:", error.message);
  process.exitCode = 1;
}
console.log(`captured ${count} screenshots`);
ws.close();
chrome.kill();
await sleep(800);
rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 });
