// The sidebar's 3D preview in a real browser, on software WebGL.
// Needs the client built from this tree, as atlas-3d-test.mjs does:
//   CHROMIUM=/path/to/chromium node ui/perspective-3d-test.mjs
// views-test.mjs covers the flat drawing used without WebGL2.
import { chromium } from "playwright-core";
import net from "node:net";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";
import { sampleGlb, samplePng } from "./sample-glb.mjs";

async function until(predicate, what = "") {
  for (let i = 0; i < 200; i++) {
    if (await predicate()) return;
    await pause(50);
  }
  throw Error("Timed out waiting " + (what || predicate));
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM, headless: true,
  args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"],
});
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-perspective3d-"));
const server = net.createServer();
let child, socket;
try {
  const art = path.join(home, "Harbor.mpackage");
  execFileSync("python3", ["-c", `
import base64,json,sys,zipfile
with zipfile.ZipFile(sys.argv[1],"w") as z:
  for name,data in json.load(sys.stdin).items(): z.writestr(name,base64.b64decode(data))
`, art], { input: JSON.stringify({
    "Harbor.xml": Buffer.from("<MudletPackage/>").toString("base64"),
    "quay.glb": sampleGlb({ png: samplePng([0, 255, 0]) }).toString("base64"),
  }) });
  const pin = path.join(home, "pin.png");
  fs.writeFileSync(pin, samplePng([250, 120, 0]));
  const script = path.join(home, "areas.lua");
  fs.writeFileSync(script, `
    local coast=addAreaName("Coast")
    local function put(id,name,x,y,z)
      addRoom(id,coast); setRoomName(id,name); setRoomCoordinates(id,x,y,z)
      setRoomEnv(id,300)
    end
    setCustomEnvColor(300,200,30,30,255)
    put(1,"Pier",0,0,0); put(2,"Arch",1,0,0); put(3,"Loft",0,1,1); put(4,"Quay",2,0,0)
    setExit(1,2,"e"); setExit(2,1,"w"); setExit(1,3,"up"); setExit(2,4,"e"); setExit(4,2,"w")
    centerview(1)
    assert(setConfig("show3dMapView",true))
    assert(setMapPerspective(1,45,270))
    local function on(name, act) tempExactMatchTrigger(name, function() act(); send("did "..name,false) end) end
    on("walk", function() assert(centerview(2)) end)
    on("back", function() assert(centerview(1)) end)
    on("turn", function() assert(shiftMapPerspective(0,90,0)) end)
    on("look", function() assert(setAreaLook(coast,{background={0,0,90}})) end)
    on("cone", function() assert(setRoomLook(2,{color={0,0,250}})) end)
    on("dock", function()
      assert(installPackage([[${art}]]))
      assert(setRoomModel(1,getMudletHomeDir().."/Harbor/quay.glb"))
      assert(setRoomModel(2,getMudletHomeDir().."/Harbor/quay.glb"))
    end)
    on("pin", function() assert(addMapMarker("watch",2,{label="WatchPin",color={247,19,193}})) end)
    on("tiles", function() assert(setConfig("mistTerrainTiles",true)) end)
    on("solid", function() assert(setConfig("mistTerrainTiles",false)) end)
    on("draw", function()
      assert(addCustomLine(1,{{0,-1,0},{1,-1,0},{1,0,0}},"e","solid line",{250,240,10},true))
    end)
    local note
    on("note", function() note=createMapLabel(coast,"MMMM",-2,2,0,10,240,250,10,240,250,40,20,false,true,"",255,255) end)
    on("wipe", function() deleteMapLabel(coast,note) end)
    on("picture", function() assert(createMapImageLabel(coast,[[${pin}]],-2,-1,0,1,1,30,true)) end)
    on("off", function() assert(setConfig("show3dMapView",false)) end)
  `);
  let diagnostics = "", received = "";
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => received += bytes.toString("latin1"));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script,
    "--allow-package-install", art],
    { stdio: ["ignore", "ignore", "pipe"] });
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics), "for the client");
  const act = async name => {
    received = "";
    socket.write(name + "\r\n");
    await until(() => received.includes(`did ${name}\r\n`), "for " + name);
  };

  const page = await browser.newPage({ viewport: { width: 1180, height: 900 } });
  const errors = [], refused = [], models = [];
  page.on("pageerror", error => errors.push(error));
  page.on("console", message => {
    if (/Content Security Policy/i.test(message.text())) refused.push(message.text());
  });
  page.on("request", request => { if (request.url().includes(".glb")) models.push(request.url()); });
  page.setDefaultTimeout(15000); // software rendering is slow
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');

  const front = page.locator("#perspective canvas[role=img]");
  const solid = page.locator("#perspective canvas.map3d");
  const label = () => front.getAttribute("aria-label");
  const settle = () => page.evaluate(() => new Promise(done =>
    requestAnimationFrame(() => requestAnimationFrame(done))));
  const shot = async name => {
    await front.evaluate(el => el.blur());
    await settle();
    const png = await front.screenshot({ caret: "initial" });
    if (name && process.env.SHOTS) fs.writeFileSync(path.join(process.env.SHOTS, name + ".png"), png);
    return png.toString("base64");
  };
  // How many pixels of the picture pass a test on r, g, b and the place from the middle.
  const count = async (data, test) => {
    const [width, pixels] = await page.evaluate(async data => {
      const image = await createImageBitmap(new Blob([Uint8Array.from(atob(data), c => c.charCodeAt(0))], { type: "image/png" }));
      const context = new OffscreenCanvas(image.width, image.height).getContext("2d");
      context.drawImage(image, 0, 0);
      const p = context.getImageData(4, 4, image.width - 8, image.height - 8).data;
      let text = "";
      for (let i = 0; i < p.length; i += 8192) text += String.fromCharCode(...p.subarray(i, i + 8192));
      return [image.width - 8, btoa(text)];
    }, data).then(([width, text]) => [width, Buffer.from(text, "base64")]);
    let found = 0;
    const height = pixels.length / 4 / width;
    for (let i = 0; i < pixels.length; i += 4) {
      const x = i / 4 % width - width / 2, y = Math.floor(i / 4 / width) - height / 2;
      if (test(pixels[i], pixels[i + 1], pixels[i + 2], x, y)) found++;
    }
    return found;
  };
  const RED = (r, g, b) => r > 60 && r > g * 2 && r > b * 2, GREEN = (r, g, b) => g > 60 && g > r * 2 && g > b * 2;
  const BLUE = (r, g, b) => b > 60 && b > r * 2 && b > g * 2, WHITE = (r, g, b) => r > 240 && g > 240 && b > 240;
  const PIN = (r, g, b) => r === 247 && g === 19 && b === 193;
  const drawn = (test, some = 40) => until(async () => await count(await shot(), test) > some, "to see " + test);

  // Solid rooms appear under the canvas people operate.
  await solid.waitFor();
  assert.equal(await solid.count(), 1);
  assert.deepEqual(await solid.evaluate(el => [el.tabIndex, el.getAttribute("aria-hidden")]), [-1, "true"]);
  assert.match(await label(), /4 rooms, tilt 45°, azimuth 270°/);
  const [over, under] = [await front.boundingBox(), await solid.boundingBox()];
  assert.deepEqual(over, under, "both canvases cover the same place");
  assert.ok(over.height >= 160 && over.width > 100);
  await drawn(RED);
  // The ring around the player. Room symbols are white too, so look on each side of it.
  for (const side of [[1, 1], [1, -1], [-1, 1], [-1, -1]])
    await drawn((r, g, b, x, y) => WHITE(r, g, b) && x * side[0] > 0 && y * side[1] > 0 && Math.hypot(x, y) > 8 && Math.hypot(x, y) < 15, 5);
  const first = await shot("sidebar");

  // Keys, buttons and a drag turn it; Home goes back.
  for (const key of ["ArrowLeft", "ArrowUp", "+"]) {
    await front.press(key);
    assert.notEqual(await shot(), first, key);
    await front.press("Home");
    assert.equal(await shot(), first, "Home after " + key);
  }
  received = "";
  const middle = { x: over.x + over.width / 2, y: over.y + over.height / 2 };
  await page.mouse.move(middle.x, middle.y);
  await page.mouse.down();
  await page.mouse.move(middle.x + 50, middle.y - 25, { steps: 5 });
  await page.mouse.up();
  assert.match(await label(), /tilt 55°, azimuth 250°/, "a drag turns the view");
  await page.mouse.move(middle.x - 50, middle.y);
  assert.match(await label(), /tilt 55°, azimuth 250°/, "and ends with the button");
  assert.notEqual(await shot("dragged"), first);
  await page.mouse.click(middle.x, middle.y);
  assert.equal(received, "", "nothing in the panel moves the player");
  await front.press("Home");
  assert.equal(await shot(), first);

  // Scripts turn it too, and floors can be hidden.
  await act("turn");
  await until(async () => /azimuth 0°/.test(await label()));
  assert.notEqual(await shot(), first);
  for (let i = 0; i < 3; i++) await act("turn");
  await until(async () => /azimuth 270°/.test(await label()));
  assert.equal(await shot(), first);
  await page.getByRole("group", { name: "Show floors" }).getByLabel("Above").uncheck();
  assert.match(await label(), /3 rooms, tilt/);
  assert.notEqual(await shot(), first, "a hidden floor");
  await page.getByRole("group", { name: "Show floors" }).getByLabel("Above").check();
  assert.equal(await shot(), first);

  // Package looks, models and pins.
  await act("look");
  await drawn(BLUE, 5000);
  await act("cone");
  await until(() => page.evaluate(() => !!current.map.perspective.looks?.[2]));
  await act("dock");
  await drawn(GREEN);
  assert.equal(models.length, 1, "one file for two rooms");
  await act("pin");
  await drawn(PIN, 5);
  await shot("furnished");

  // The model stays while the player walks: no second fetch, no plain rooms.
  await act("walk");
  await until(() => page.evaluate(() => current.map.perspective.rooms[0].id === 2));
  assert.ok(await count(await shot("walked"), GREEN) > 40, "models are there at once");
  await act("back");
  await until(() => page.evaluate(() => current.map.perspective.rooms[0].id === 1));
  assert.equal(models.length, 1, "a walk loads nothing again");

  // The 3D canvas goes away with its panel, and with tiles.
  const summary = page.locator("#perspective > summary");
  await summary.click();
  await solid.waitFor({ state: "detached" });
  await summary.click();
  await solid.waitFor();
  await act("tiles");
  await solid.waitFor({ state: "detached" });
  await act("solid");
  await solid.waitFor();
  await drawn(GREEN);

  // A lost graphics context leaves the flat drawing; opening the panel retries.
  await solid.evaluate(el => el.getContext("webgl2").getExtension("WEBGL_lose_context").loseContext());
  await solid.waitFor({ state: "detached" });
  assert.ok(await count(await shot("flat"), RED) > 40, "the flat rooms");
  assert.equal(await count(await shot(), GREEN), 0);
  await act("walk");
  await until(() => page.evaluate(() => current.map.perspective.rooms[0].id === 2));
  assert.equal(await solid.count(), 0, "no retry by itself");
  await summary.click();
  await summary.click();
  await solid.waitFor();
  await drawn(GREEN);

  // A custom line replaces the straight exit, and labels lie on the floor.
  const YELLOW = (r, g, b) => r > 150 && g > 150 && b < 90, TEAL = (r, g, b) => r < 90 && g > 150 && b > 150;
  await act("back");
  await until(() => page.evaluate(() => current.map.perspective.rooms[0].id === 1));
  for (const mode of ["solid", "flat"]) {
    if (mode === "flat") {
      await solid.evaluate(el => el.getContext("webgl2").getExtension("WEBGL_lose_context").loseContext());
      await solid.waitFor({ state: "detached" });
    } else {
      const bare = await shot("bare");
      assert.deepEqual([await count(bare, YELLOW), await count(bare, TEAL)], [0, 0]);
      await act("draw");
      await drawn(YELLOW);
      await act("note");
    }
    await drawn(TEAL, 200);
    const both = await shot("lines-" + mode);
    // The room is at the middle. The line leaves it downwards, the label is up and left.
    const below = await count(both, (r, g, b, x, y) => YELLOW(r, g, b) && y > 10);
    assert.ok(below > 20, mode + ": the line, " + below);
    assert.ok(await count(both, (r, g, b, x, y) => TEAL(r, g, b) && x < 0 && y < 0) > 200, mode + ": the label");
    assert.equal(await count(both, (r, g, b, x, y) => TEAL(r, g, b) && y > 5), 0, mode + ": the label is not mirrored");
    const links = await page.evaluate(() => withLines(current.map.perspective).edges);
    assert.deepEqual(links.map(String).sort(), ["1,3", "2,4"]);
  }
  await act("wipe");
  await until(async () => await count(await shot(), TEAL) === 0, "for the label to go");
  const ORANGE = (r, g, b) => r > 200 && g > 80 && g < 160 && b < 40;
  assert.equal(await count(await shot(), ORANGE), 0);
  await act("picture");
  await drawn(ORANGE, 100); // the flat drawing
  await page.click("#perspective summary");
  await page.click("#perspective summary");
  await solid.waitFor();
  await drawn(ORANGE, 100); // and WebGL
  await shot("picture");

  await act("off");
  await solid.waitFor({ state: "detached" });
  await page.locator("#perspective").waitFor({ state: "hidden" });
  assert.deepEqual(errors, []);
  assert.deepEqual(refused, []);
  console.log("perspective 3d ok");
} finally {
  await browser.close();
  child?.kill();
  socket?.destroy();
  server.close();
  fs.rmSync(home, { recursive: true, force: true });
}
