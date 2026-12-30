// A page with nothing to do rests: it hardly asks, and still shows news at once.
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
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-console-"));
const server = net.createServer();
let child;
try {
  let socket, done, diagnostics = "";
  server.on("connection", peer => { socket = peer; peer.on("data", bytes => { if (String(bytes).includes("done")) done = performance.now(); }); });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  // As from the connection manager, whose games all share a theme.
  const theme = path.join(home, "theme");
  fs.writeFileSync(theme, "dark \n");
  const script = path.join(home, "busy.lua");
  fs.writeFileSync(script, `
    tempExactMatchTrigger("work", function() tempTimer(0.5, function()
      local till = os.clock() + 4.5
      while os.clock() < till do end
      send("done", false)
    end) end)
  `);
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
    { stdio: ["ignore", "ignore", "pipe"], env: { ...process.env, MIST_UI_THEME_FILE: theme } });
  child.stderr.on("data", bytes => diagnostics += bytes);
  for (let i = 0; !socket || !/Console: .*#[0-9a-f]{64}/.test(diagnostics); i++) {
    assert(i < 200, "the client did not start");
    await pause(50);
  }
  const page = await browser.newPage({ viewport: { width: 1180, height: 760 } });
  const errors = [];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  let asked = 0;
  page.on("request", request => { if (request.url().endsWith("/state")) asked++; });
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  await pause(1500);
  asked = 0;
  await pause(4500);
  assert(asked <= 3, `a resting page asked ${asked} times in 4.5 s`);

  // In the middle of a rest.
  const shows = async text => {
    const began = performance.now();
    socket.write(text + "\r\n");
    await page.waitForFunction(text => document.querySelector("#log").textContent.includes(text), text, { polling: 10 });
    return performance.now() - began;
  };
  const took = await shows("first news");
  assert(took < 1000, `news took ${took} ms`);

  // Saving the display settings waits for a fresh answer. It does not wait for the rest to end.
  await page.click("#options-menu summary");
  await page.click("#display-open");
  await page.click("#pref-general");
  await page.uncheck("[name=activity]");
  // The new state can reach the page before the reply to the save, and a new rest begins.
  await page.route("**/display", async route => {
    const response = await route.fetch();
    await pause(400);
    await route.fulfill({ response });
  });
  await pause(1000);
  const saved = performance.now();
  await page.click("#display-apply");
  await page.waitForSelector("#display", { state: "hidden" });
  assert(performance.now() - saved < 2000, `saving took ${performance.now() - saved} ms`);
  assert.equal(await page.textContent("#status"), "Connected");

  // The notice about a busy script goes when it ends, also if nothing else changes.
  // The notice makes the output smaller. Not every page reports that.
  await page.route("**/input", route =>
    route.request().postDataJSON()?.type === "resize" ? route.fulfill({ status: 204 }) : route.continue());
  socket.write("work\r\n");
  await page.waitForSelector("#stuck-bar", { state: "visible", timeout: 8000 });
  await page.waitForSelector("#stuck-bar", { state: "hidden" });
  assert(done && performance.now() - done < 1500, `the notice stayed ${performance.now() - done} ms`);

  // After a failed request the page asks soon until the client answers again.
  await page.evaluate(() => {
    globalThis.seen = [];
    const status = document.querySelector("#status");
    new MutationObserver(() => seen.push([status.textContent, performance.now()]))
      .observe(status, { childList: true, characterData: true, subtree: true });
  });
  let failed = 0;
  await page.route("**/state", route => failed++ ? route.continue() : route.abort());
  await shows("second news"); // The rest may also end by itself first.
  await page.waitForFunction(() => seen.length > 1);
  const [[lost, from], [back, to]] = await page.evaluate(() => seen);
  assert.deepEqual([lost, back], ["Offline", "Connected"]);
  assert(to - from < 2500, `back after ${to - from} ms`);
  assert.deepEqual(errors, []);
  console.log("rest passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home, { recursive: true, force: true });
}
