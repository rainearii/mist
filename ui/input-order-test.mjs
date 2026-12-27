// Input reaches the host in the order it was made, even when the browser
// delivers a later request first. Build the Rust binary first. Set CHROMIUM.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

async function until(predicate, message) {
  for (let i = 0; i < 200; i++) {
    if (predicate()) return;
    await pause(50);
  }
  throw Error(message);
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-console-"));
const server = net.createServer();
let child;
try {
  const script = path.join(home, "order.lua");
  fs.writeFileSync(script, `
    tempKey(mudlet.key.F8,function() send("key",false) end)
    registerAnonymousEventHandler("sysWindowResizeEvent",function(_,w,h) send("size "..w,false) end)
  `);
  let socket, diagnostics = "", received = "";
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => received += bytes.toString());
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
    { stdio: ["ignore", "ignore", "pipe"] });
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics), "The client did not start");
  const page = await browser.newPage({ viewport: { width: 1200, height: 760 } });
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  await until(() => /size \d+/.test(received), "No window size arrived");
  await pause(300);

  // Hold up the first request that matches, as a busy computer can.
  let slow, held = 0, refuse = 0;
  await page.route("**/input", async route => {
    const data = route.request().postDataJSON();
    if (refuse && data.type === "resize") { refuse--; return route.abort(); }
    if (slow?.(data)) { slow = undefined; held++; await pause(400); }
    await route.continue();
  });
  const line = page.locator("#line");
  slow = data => data.text === "first";
  await line.fill("first");
  await line.press("Enter");
  await line.press("F8");
  await line.fill("second");
  await line.press("Enter");
  await until(() => ["first", "key", "second"].every(word => received.includes(word)), "A command did not arrive");
  assert.equal(held, 1);
  assert.deepEqual(received.match(/first|key|second/g), ["first", "key", "second"]);

  // The host must end up with the size the window has now.
  const widths = () => [...received.matchAll(/size (\d+)/g)].map(match => Number(match[1]));
  const surface = () => page.locator("#surface").evaluate(node => node.clientWidth);
  slow = data => data.type === "resize";
  await page.setViewportSize({ width: 1000, height: 760 });
  await until(() => held === 2, "The first size was not sent");
  await page.setViewportSize({ width: 800, height: 760 });
  await pause(1000);
  assert.equal(widths().at(-1), await surface(), "an older window size arrived last");

  // A size that was lost on the way is sent again.
  refuse = 9;
  await page.setViewportSize({ width: 1100, height: 760 });
  await until(() => refuse < 9, "The size was not sent");
  await pause(300);
  refuse = 0;
  const wide = await surface();
  await until(() => widths().at(-1) === wide, "A lost window size was not sent again");
  console.log("Input order checks passed");
} finally {
  child?.kill("SIGKILL");
  await browser.close();
  server.close();
  fs.rmSync(home, { recursive: true, force: true });
}
process.exit(0);
