// The player's room in the styles of setConfig("mapPlayerRoomStyle") on every map,
// and the area map's plain rooms when zoomed out.
// Build the Rust binary first. Set CHROMIUM to a local executable.
// SHOTS=<folder> also saves a picture of each style.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

async function until(predicate, what) {
  for (let i = 0; i < 200; i++) {
    if (await predicate()) return;
    await pause(50);
  }
  throw Error("Timed out waiting for " + what);
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true,
  args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"] });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-console-"));
const server = net.createServer();
let child, socket;
try {
  const script = path.join(home, "marker.lua");
  // Pairs of linked neighbours one unit apart; the pairs are linked in rows, 60 apart.
  fs.writeFileSync(script, `
    local area=addAreaName("Coast")
    setCustomEnvColor(300,120,130,140,255)
    for y=0,9 do for x=0,9 do
      local id=y*20+x*2+1
      addRoom(id,area); setRoomCoordinates(id,x*60,y*60,0); setRoomEnv(id,300)
      addRoom(id+1,area); setRoomCoordinates(id+1,x*60+1,y*60,0); setRoomEnv(id+1,300)
      setExit(id,id+1,"e"); setExit(id+1,id,"w")
      if x>0 then setExit(id-1,id,"e"); setExit(id,id-1,"w") end
    end end
    centerview(1); createMapView()
    tempExactMatchTrigger("one map",closeAllMapViews)
    tempRegexTrigger("^style (\\\\w+)$",function()
      assert(setConfig("mapPlayerRoomStyle",matches[2]))
      assert(setConfig("mapPlayerRoomOuterColor","#00ff00")); assert(setConfig("mapPlayerRoomInnerColor","#ff00ff"))
    end)
    tempRegexTrigger("^size (\\\\d+) (\\\\d+)$",function()
      assert(setConfig("mapPlayerRoomOuterDiameter",tonumber(matches[2])))
      assert(setConfig("mapPlayerRoomInnerDiameter",tonumber(matches[3])))
    end)
  `);
  let diagnostics = "";
  server.on("connection", peer => { socket = peer; peer.resume(); });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
    { stdio: ["ignore", "ignore", "pipe"] });
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics), "the client");
  const page = await browser.newPage({ colorScheme: "dark", deviceScaleFactor: 2, viewport: { width: 1180, height: 760 } });
  const errors = [];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
  await page.waitForFunction(() => current?.map?.rooms.length > 1 && current.views?.length === 1);

  // Pixels of each colour that only a marker has here.
  const inks = canvas => canvas.evaluate(canvas => {
    const { data } = canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height);
    const seen = { red: 0, yellow: 0, blue: 0, green: 0, magenta: 0, gold: 0 };
    const near = (i, r, g, b) => data[i + 3] > 200 && Math.abs(data[i] - r) < 24 && Math.abs(data[i + 1] - g) < 24 && Math.abs(data[i + 2] - b) < 24;
    for (let i = 0; i < data.length; i += 4) {
      if (near(i, 255, 0, 0)) seen.red++;
      if (near(i, 255, 255, 0)) seen.yellow++;
      if (near(i, 0, 0, 255)) seen.blue++;
      if (near(i, 0, 255, 0)) seen.green++;
      if (near(i, 255, 0, 255)) seen.magenta++;
      if (near(i, 251, 214, 149)) seen.gold++;
    }
    return Object.keys(seen).filter(k => seen[k] > 4);
  });
  const sidebar = page.locator("#map"), second = page.locator(".map-view canvas").first();
  const set = async (line, test) => { socket.write(line + "\r\n"); await until(() => page.evaluate(test), line); };
  const shot = async name => { if (process.env.SHOTS) await sidebar.screenshot({ path: path.join(process.env.SHOTS, name + ".png") }); };

  // The original style leaves Mist's gold ring alone.
  assert.deepEqual(await inks(sidebar), ["gold"]);
  assert.equal(await page.evaluate(() => current.map.marker), null);
  await shot("original");
  const styles = { redRing: ["red"], blueYellowRing: ["yellow", "blue"], customRing: ["green", "magenta"] };
  for (const [i, [name, colors]] of Object.entries(styles).entries()) {
    await set("style " + name, `current.map.marker?.[0] === ${i + 1}`);
    assert.deepEqual(await inks(sidebar), colors, name);
    // The other view keeps the gold ring around its centre.
    assert.deepEqual(await inks(second), [...colors, "gold"], name + " in a second view");
    await shot(name);
  }
  // The hole and the size are followed, from the smallest to the largest.
  const spread = () => sidebar.evaluate(canvas => {
    const { data } = canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height);
    let [left, right] = [canvas.width, 0];
    for (let i = 0; i < data.length; i += 4) if (data[i] < 24 && data[i + 1] > 230 && data[i + 2] < 24) {
      const x = i / 4 % canvas.width; left = Math.min(left, x); right = Math.max(right, x);
    }
    return right - left;
  });
  const usual = await spread();
  await set("size 200 0", "current.map.marker[1] === 200 && current.map.marker[2] === 0");
  const wide = await spread();
  assert.ok(Math.abs(wide / usual - 200 / 120) < 0.15, `${usual} to ${wide}`);
  await shot("largest");
  await set("size 50 96", "current.map.marker[1] === 50");
  assert.ok(await spread() < usual * 0.6);
  await set("size 120 70", "current.map.marker[1] === 120");

  // The area map, zoomed out: no outlines, and no exit that its rooms cover.
  await set("one map", "!current.views?.length");
  await set("style redRing", "current.map.marker[0] === 1");
  await page.click("#atlas-open");
  const atlas = page.locator("#atlas-canvas");
  await page.waitForFunction(() => document.querySelector("#atlas-status").textContent.startsWith("200 rooms"));
  await page.evaluate(() => {
    window.drawn = {};
    for (const name of ["strokeRect", "lineTo"]) {
      const real = CanvasRenderingContext2D.prototype[name];
      CanvasRenderingContext2D.prototype[name] = function (...args) {
        if (this.canvas.id === "atlas-canvas") window.drawn[name] = (window.drawn[name] ?? 0) + 1;
        return real.apply(this, args);
      };
    }
  });
  const press = async key => { await page.evaluate(() => { window.drawn = {}; }); await atlas.press(key); return page.evaluate(() => window.drawn); };
  const whole = await press("Home");
  if (process.env.SHOTS) await atlas.screenshot({ path: path.join(process.env.SHOTS, "atlas-out.png") });
  assert.deepEqual(whole, { lineTo: 180 }, "only the 90 long links, each way");
  assert.ok((await inks(atlas)).includes("red"), "the marker stays visible");
  assert.ok(await atlas.evaluate(canvas => {
    const { data } = canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height);
    let rooms = 0;
    for (let i = 0; i < data.length; i += 4) if (data[i] === 120 && data[i + 1] === 130 && data[i + 2] === 140) rooms++;
    return rooms > 400;
  }), "rooms keep their own colour");
  let near; // far enough in, outlines and every exit come back
  for (let i = 0; i < 12 && !near?.strokeRect; i++) near = await press("+");
  assert.ok(near.strokeRect > 0 && near.lineTo > 0);
  // A script can change the marker while the area map is open.
  await page.click("#atlas-here");
  assert.ok((await inks(atlas)).includes("red"));
  socket.write("style customRing\r\n");
  await until(async () => (await inks(atlas)).includes("green"), "the new style in the area map");

  // The 3D ring takes the colour and size.
  await page.evaluate(() => {
    const real = MapView.View.prototype.wear;
    MapView.View.prototype.wear = function (look) { window.solid = this; return real.call(this, look); };
  });
  await page.click("#atlas-3d");
  await page.locator("#atlas-body .map3d").first().waitFor();
  const ring = () => page.evaluate(() => [solid.player.material.color.getHexString(), solid.player.scale.x]);
  await page.waitForFunction(() => window.solid?.player.visible);
  const [color, scale] = await ring();
  assert.equal(color, "00ff00");
  socket.write("style blueYellowRing\r\nsize 180 70\r\n");
  await until(async () => (await ring())[0] === "ffff00", "the new style in 3D");
  await until(async () => Math.abs((await ring())[1] / scale - 1.5) < 0.01, "the new size in 3D");
  assert.deepEqual(errors, []);
  console.log("ok: player marker on every map, and plain rooms when zoomed out");
} catch (error) {
  console.error(error);
  process.exitCode = 1;
} finally {
  child?.kill();
  socket?.destroy();
  server.close();
  await browser.close();
  fs.rmSync(home, { recursive: true, force: true });
}
