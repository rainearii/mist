// The map says when it shows a saved room, and the vitals say why they are empty.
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
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-last-location-"));
const server = net.createServer();
let child;
try {
  const script = path.join(home, "coast.lua");
  fs.writeFileSync(script, `
    local area=addAreaName("Coast")
    addRoom(1,area); setRoomName(1,"Pier")
    addRoom(2,area); setRoomName(2,"Beach"); setRoomCoordinates(2,1,0,0)
    centerview(1)
    tempExactMatchTrigger("walk",function() centerview(2) end)
    tempExactMatchTrigger("view",function() assert(createMapView(area)) end)
  `);
  let socket, diagnostics = "";
  server.on("connection", peer => { socket = peer; peer.resume(); peer.on("error", () => {}); });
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
  const spoken = id => page.locator(id).getAttribute("aria-label");
  const label = page.locator("#room-stale");
  const vitals = () => page.textContent("#vitals");

  // The script placed the player before the connection, as a saved map does.
  await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
  await label.waitFor();
  assert.equal(await label.textContent(), "Last known location");
  assert.equal(await page.textContent("#room"), "Pier");
  assert.match(await spoken("#map"), /Last known location Pier/);
  assert.doesNotMatch(await spoken("#map"), /Current room/);
  const [map, note] = await Promise.all([page.locator("#map").boundingBox(), label.boundingBox()]);
  assert.ok(note.y >= map.y + map.height, "the label is below the map");
  assert.ok(note.height < 24, "the label stays on one line beside the buttons");

  // GMCP is off until the game turns it on.
  assert.equal(await vitals(), "GMCP is off, so there are no vitals");
  socket.write(Buffer.from([255, 251, 201]));
  await until(async () => await vitals() === "Waiting for GMCP vitals");

  // A script confirms the room without GMCP.
  socket.write("view\r\nwalk\r\n");
  await label.waitFor({ state: "hidden" });
  assert.equal(await page.textContent("#room"), "Beach");
  assert.match(await spoken("#map"), /Current room Beach/);
  const view = ".map-view canvas";
  await until(async () => /You are/.test(await spoken(view)));

  // Losing the connection makes it an old location again.
  socket.destroy();
  await label.waitFor();
  assert.match(await spoken("#map"), /Last known location Beach/);
  assert.match(await spoken(view), /last known location/i);
  await until(async () => await vitals() === "Not connected, so there are no vitals");
  assert.deepEqual(errors, []);
  console.log("PASS last location");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home, { recursive: true, force: true });
}
