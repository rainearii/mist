// A script with a map of its own turns Mist's off and on again (mistBuiltInMap).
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

async function until(predicate) {
  for (let i = 0; i < 200; i++) {
    if (await predicate()) return;
    await pause(50);
  }
  throw Error("Timed out waiting for loopback client");
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-own-map-"));
const server = net.createServer();
let child;
try {
  const script = path.join(home, "own.lua");
  fs.writeFileSync(script, `
    local area=addAreaName("Coast")
    addRoom(1,area); setRoomName(1,"Pier"); centerview(1)
    assert(getConfig("mistBuiltInMap")==true)
    tempExactMatchTrigger("mine",function() assert(setConfig("mistBuiltInMap",false)); echo("OFF") end)
    tempExactMatchTrigger("yours",function() assert(setConfig("mistBuiltInMap",true)); echo("ON") end)
    tempExactMatchTrigger("view",function() assert(createMapView(area)) end)
  `);
  let socket, diagnostics = "";
  server.on("connection", peer => { socket = peer; peer.resume(); });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
    { stdio: ["ignore", "ignore", "pipe"] });
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
  const page = await browser.newPage({ viewport: { width: 1180, height: 760 } });
  const errors = [];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const shown = id => page.locator(id).isVisible();
  const tell = async (line, wanted) => {
    socket.write(line + "\r\n");
    await until(() => page.evaluate(value => (current?.builtInMap !== false) === value, wanted));
  };
  await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
  assert(await shown("#chart"));
  await tell("mine", false);
  assert(!await shown("#side"), "the map panel closes");
  assert(!await shown(':is(#toggle,#toolbar [data-for="show-map"]):visible'), "the Map button goes");
  assert(await page.locator("#show-map").evaluate(button => button.hidden), "so does Show map");
  await page.keyboard.press("Alt+M");
  assert(!await shown("#side"), "the shortcut does nothing");

  // A view the script made itself still has its place in the sidebar.
  socket.write("view\r\n");
  await page.click(".view-dock");
  assert(await shown("#side") && await shown(':is(#toggle,#toolbar [data-for="show-map"]):visible'), "docking a view opens the panel");
  assert(await shown("#extra-maps .view-dock"));
  assert(!await shown("#chart") && !await shown("#map-footer"), "without Mist's own map");
  await page.click(".view-dock");
  assert(!await shown("#side") && !await shown(':is(#toggle,#toolbar [data-for="show-map"]):visible'), "an empty panel closes again");

  await tell("yours", true);
  assert(await shown(':is(#toggle,#toolbar [data-for="show-map"]):visible'));
  await until(() => shown("#chart"));
  assert.deepEqual(errors, []);
  console.log("PASS own map");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home, { recursive: true, force: true });
}
