// Emergency stop reaches Lua that never ends, and a burst that triggers slow down.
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
import { quit } from "./quit.mjs";

async function until(predicate) {
  for (let i = 0; i < 200; i++) {
    if (await predicate()) return;
    await pause(50);
  }
  throw Error("Timed out waiting for loopback client");
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mist-stop-"));
const server = net.createServer();
let child, socket;
try {
  const script = path.join(home, "character.lua");
  fs.writeFileSync(script, `
    hits = 0
    for i = 1, 5000 do tempTrigger("nomatch" .. i, function() end) end
    tempTrigger("orc", function() hits = hits + 1 end)
    tempTrigger("spin", function()
      while true do pcall(function() while true do end end) end
    end)
    tempAlias("^hits$", function() send("hits " .. hits, false) end)
  `);
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const peer = once(server, "connection");
  let diagnostics = "", received = "";
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
    { stdio: ["ignore", "ignore", "pipe"] });
  child.stderr.on("data", bytes => diagnostics += bytes);
  await until(() => /Console: .*#[0-9a-f]{64}/.test(diagnostics));
  [socket] = await peer;
  socket.on("error", () => {});
  socket.on("data", bytes => received += bytes.toString("latin1"));
  const page = await browser.newPage();
  page.setDefaultTimeout(10000);
  page.on("pageerror", error => { throw error; });
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const field = page.locator("#line:enabled"), stop = page.locator("#foot-stop");
  await field.waitFor();
  const shown = text => page.locator("#log", { hasText: text }).waitFor();
  const paused = on => page.waitForSelector(`#foot-stop[aria-pressed=${on}]`);
  const type = async text => {
    await field.fill(text);
    await field.press("Enter");
  };

  // A trigger that never ends. The page notices, and the button ends it.
  socket.write("An old line\r\n");
  await shown("An old line");
  socket.write("spin\r\n");
  await page.locator("#stuck-text", { hasText: "Scripts are busy" }).waitFor();
  assert.ok(await stop.isEnabled());
  let pressed = performance.now();
  await stop.click();
  await paused(true);
  const loop = performance.now() - pressed;
  assert.ok(loop < 1500, `the loop ended after ${loop} ms`);
  await page.locator("#stuck-bar").waitFor({ state: "hidden" });

  // The errors name the trigger's script and line.
  await page.evaluate(() => document.querySelector("#show-errors").click());
  await page.locator("#error-list", { hasText: /:\d+: Stopped by Emergency stop/ }).waitFor();
  await page.keyboard.press("Escape");

  // The console is back, with its text. Commands reach the game, triggers rest.
  await shown("An old line");
  await type("look");
  await until(() => received.includes("look\r\n"));
  socket.write("An orc arrives\r\n");
  await shown("An orc arrives");
  await stop.click();
  await paused(false);
  await type("hits");
  await until(() => received.includes("hits 0\r\n"));

  // A burst that the triggers need far longer for than the text does.
  const lines = 200000;
  socket.write(Array.from({ length: lines }, (_, n) => `orc ${n + 1}\r\n`).join(""));
  await pause(300);
  pressed = performance.now();
  await page.keyboard.press("Control+Alt+s");
  await paused(true);
  const burst = performance.now() - pressed;
  assert.ok(burst < 3000, `the burst was stopped after ${burst} ms`);
  await shown(`orc ${lines}`);
  await stop.click();
  await paused(false);
  await type("hits");
  await until(() => /hits [1-9]\d*\r\n/.test(received));
  const hits = Number(received.match(/hits ([1-9]\d*)\r\n/)[1]);
  assert.ok(hits < lines / 2, `${hits} lines still ran triggers`);
  console.log(`Loop stopped in ${Math.round(loop)} ms, burst in ${Math.round(burst)} ms after ${hits} lines.`);

  const gone = once(child, "exit");
  await quit(diagnostics);
  await gone;
} finally {
  await browser.close();
  socket?.destroy();
  if (child?.exitCode === null) child.kill("SIGKILL");
  server.close();
  fs.rmSync(home, { recursive: true, force: true });
}
