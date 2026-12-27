// The size of a dock survives a page reload and a restart of the client.
// Build the Rust binary first. Set CHROMIUM to a local executable.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-dock-"));
const script = path.join(home, "windows.lua"), file = path.join(home, "own-windows.json");
fs.writeFileSync(script, `Geyser.UserWindow:new{name="chat",titleText="Chat",docked=true,dockPosition="right",restoreLayout=true}`);
const server = net.createServer(peer => { peer.on("error", () => {}); peer.write("hello\r\n"); });
server.listen(0, "127.0.0.1");
await once(server, "listening");
let child;

async function until(predicate, what) {
  for (const end = performance.now() + 8000; performance.now() < end; await pause(50)) if (await predicate()) return;
  throw Error("Timed out waiting for " + what);
}
async function start() {
  let log = "";
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
    { stdio: ["ignore", "ignore", "pipe"] });
  child.stderr.on("data", bytes => log += bytes);
  await until(() => /Console: .*#[0-9a-f]{64}/.test(log), "the client");
  const url = log.match(/Console: (http:\S+)/)[1];
  return { url, stop: async () => {
    const exit = once(child, "exit"), { origin, hash } = new URL(url);
    await fetch(origin + "/input", { method: "POST", body: '{"type":"quit"}',
      headers: { "Content-Type": "application/json", Authorization: "Bearer " + hash.slice(1) } });
    await exit;
  } };
}
const width = async page => Math.round((await page.locator('[data-name="chat"]').boundingBox()).width);
const saved = () => fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, "utf8")).docks ?? {} : {};
async function open(url, want) {
  const page = await browser.newPage({ viewport: { width: 1400, height: 800 } });
  await page.goto(url);
  await page.locator('[data-name="chat"]').waitFor();
  await until(async () => await width(page) === want, `a dock of ${want}, not ${await width(page)}`);
  return page;
}
try {
  let client = await start();
  let page = await open(client.url, 360);
  const second = await open(client.url, 360);
  const grip = await page.getByRole("separator", { name: "Resize right windows" }).boundingBox();
  await page.mouse.move(grip.x + 3, grip.y + 100);
  await page.mouse.down();
  await page.mouse.move(grip.x - 147, grip.y + 100, { steps: 4 });
  await page.mouse.up();
  assert.equal(await width(page), 510);
  await until(() => saved().right === 510, "the saved size");
  await until(async () => await width(second) === 510, "the other page");
  await second.close();
  // A smaller page shows less of it, but does not change what is kept.
  await page.setViewportSize({ width: 600, height: 700 });
  await until(async () => await width(page) === 420, "the smaller page");
  await pause(600);
  assert.equal(saved().right, 510);
  await page.close();
  page = await open(client.url, 510);
  await page.close();
  await client.stop();

  client = await start();
  page = await open(client.url, 510);
  const divider = page.getByRole("separator", { name: "Resize right windows" });
  for (let i = 0; i < 5; i++) await divider.press("ArrowLeft");
  assert.equal(await width(page), 560);
  await until(() => saved().right === 560, "the last of several steps");
  await pause(500);
  assert.equal(await width(page), 560);
  await divider.press("Enter"); // Automatic again, and that is remembered too.
  await until(() => !("right" in saved()), "the automatic size");
  await page.close();
  page = await open(client.url, 360);
  await client.stop();
  console.log("Dock sizes survive a reload and a restart");
} finally {
  child?.kill();
  await browser.close();
  server.close();
  fs.rmSync(home, { recursive: true, force: true });
}
