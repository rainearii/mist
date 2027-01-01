// The room atlas's 3D view in a real browser, on software WebGL.
// Needs the client built from this tree (cargo build -p mud-client; the UI is
// compiled in), playwright-core in ui/node_modules and a Chromium executable:
//   CHROMIUM=/path/to/chromium node ui/atlas-3d-test.mjs
// MUD_CLIENT overrides the binary, default target/debug/mist-client.
// SHOTS=/some/dir also saves the 3D pictures there.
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

async function until(predicate) {
  for (let i = 0; i < 200; i++) {
    if (await predicate()) return;
    await pause(50);
  }
  throw Error("Timed out waiting");
}
const UNAVAILABLE = "3D view unavailable. Showing the 2D map.";
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM, headless: true,
  args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"],
});
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-atlas3d-"));
const config = fs.mkdtempSync(path.join(os.tmpdir(), "mud-atlas3d-config-"));
const pack = (file, files) => execFileSync("python3", ["-c", `
import base64,json,sys,zipfile
with zipfile.ZipFile(sys.argv[1],"w") as z:
  for name,data in json.load(sys.stdin).items(): z.writestr(name,base64.b64decode(data))
`, file], { input: JSON.stringify(Object.fromEntries(Object.entries(files)
  .map(([name, data]) => [name, Buffer.from(data).toString("base64")]))) });
const server = net.createServer();
let child, socket;
try {
  // A package of room models, installed while the client runs.
  const png = samplePng([0, 255, 0]), art = path.join(home, "Harbor.mpackage");
  pack(art, {
    "Harbor.xml": "<MudletPackage/>",
    "quay.glb": sampleGlb({ png }),
    "mirror.glb": sampleGlb({ png, nodes: [{ mesh: 0, scale: [-1, 1, 1] }] }),
    "broken.glb": sampleGlb({ png }).subarray(0, -4),
    // The client checks a texture's header; only the page finds this damage.
    "torn.glb": sampleGlb({ png: Buffer.concat([png.subarray(0, 41), Buffer.alloc(40)]) }),
  });
  // And one of shaders, with a later version that changes one file.
  const paint = path.join(home, "Paint.mpackage"), glsl = "void room(inout vec3 color, inout vec3 glow, vec3 at, vec3 normal, float time) ";
  const paints = {
    "Paint.xml": "<MudletPackage/>",
    // Place and direction as light, which no lamp changes.
    "still.frag": glsl + "{ color = vec3(step(1., at.z)); glow = vec3(at.x / 8., at.y / 4., normal.z); }",
    "clock.frag": glsl + "{ color = vec3(0.); glow = vec3(0., step(.5, fract(time)), 0.); }",
    "broken.frag": glsl + "{ color = nothing; }",
  };
  pack(paint, paints);
  const repaint = path.join(home, "later/Paint.mpackage");
  fs.mkdirSync(path.dirname(repaint));
  pack(repaint, { ...paints, "still.frag": glsl + "{ color = vec3(0.); glow = vec3(0., 0., 1.); }" });
  const script = path.join(home, "areas.lua");
  fs.writeFileSync(script, `
    local coast=addAreaName("Coast")
    addRoom(1,coast); setRoomName(1,"Pier"); centerview(1)
    addRoom(2,coast); setRoomName(2,"Arch"); setRoomCoordinates(2,2,0,0)
    addRoom(3,coast); setRoomName(3,"Beacon"); setRoomCoordinates(3,0,2,1)
    local other=addAreaName("Other")
    addRoom(5,other); setRoomName(5,"Reef")
    addRoom(6,other); setRoomName(6,"Shoal"); setRoomCoordinates(6,2,2,0)
    local gallery=addAreaName("Gallery")
    local function exhibit(id, name, x, y, look)
      addRoom(id,gallery); setRoomName(id,name); setRoomCoordinates(id,x,y,0)
      assert(setRoomLook(id,look))
    end
    exhibit(11,"Plinth",0,0,{color={120,0,0}})
    exhibit(12,"Lamp",2,0,{color={120,0,0},glow=1})
    exhibit(13,"Pane",4,0,{color={120,0,0},opacity=0.5})
    exhibit(14,"Ghost",6,0,{color={120,0,0},opacity=0})
    exhibit(15,"Spire",8,0,{color={0,120,0},shape="cone",scale={1,1,3}})
    exhibit(16,"Distant",0,8,{color={120,0,0}})
    local paper={0,0,60}
    assert(setAreaLook(gallery,{background=paper,light=0.5}))
    tempTrigger("fog rolls in", function()
      assert(setAreaLook(gallery,{background=paper,light=0.5,fog=1}))
      send("foggy",false)
    end)
    tempTrigger("a ship arrives", function()
      assert(installPackage([[${art}]]))
      local port=addAreaName("Port")
      local function berth(id, name, x, y, z)
        addRoom(id,port); setRoomName(id,name); setRoomCoordinates(id,x,y,z)
        assert(setRoomLook(id,{color={120,0,0}}))
      end
      berth(31,"Quay",0,0,0); berth(32,"Mirror",2,0,0); berth(33,"Missing",4,0,0); berth(34,"Broken",6,0,0)
      berth(35,"Torn",8,0,0); berth(36,"Shared",0,4,0); berth(37,"Loft",4,4,1)
      for id,file in pairs({[31]="quay",[32]="mirror",[33]="missing",[34]="broken",[35]="torn"}) do
        assert(setRoomModel(id,getMudletHomeDir().."/Harbor/"..file..".glb"))
      end
      setRoomEnv(36,300); setRoomEnv(37,300)
      assert(setEnvModel(300,"Harbor/quay.glb",{scale=1.5,rotation=45}))
      send("docked",false)
    end)
    tempTrigger("a signwriter arrives", function()
      local lane=addAreaName("Lane")
      assert(setAreaLook(lane,{background={0,0,60}}))
      for id,r in pairs({[51]={"Stile",0,0},[52]={"Gate",8,4}}) do
        addRoom(id,lane); setRoomName(id,r[1]); setRoomCoordinates(id,r[2],r[3],0)
        assert(setRoomLook(id,{color={120,0,0}}))
      end
      setExit(51,52,"ne")
      assert(addCustomLine(51,{{8,0,0},{8,4,0}},"ne","solid line",{250,240,10},true))
      createMapLabel(lane,"MMMM",2,3,0,10,240,250,10,240,250,30,20,false,true,"",255,255)
      send("signed",false)
    end)
    tempTrigger("a painter arrives", function()
      assert(installPackage([[${paint}]]))
      local studio=addAreaName("Studio")
      assert(setAreaLook(studio,{background={0,0,0}}))
      for id,r in pairs({[41]={"Canvas",4,2,0,401},[42]={"Clock",0,0,0,402},[43]={"Smudge",8,0,0,403},[44]={"Attic",4,4,1,401}}) do
        addRoom(id,studio); setRoomName(id,r[1]); setRoomCoordinates(id,r[2],r[3],r[4]); setRoomEnv(id,r[5])
        assert(setRoomLook(id,{color={120,0,0}}))
      end
      assert(setEnvShader(401,"Paint/still.frag"))
      assert(setEnvShader(402,getMudletHomeDir().."/Paint/clock.frag",{speed=1}))
      assert(setEnvShader(403,"Paint/broken.frag"))
      send("painted",false)
    end)
    tempTrigger("a repaint follows", function()
      assert(uninstallPackage("Paint"))
      assert(installPackage([[${repaint}]]))
      send("repainted",false)
    end)
    setExit(1,2,"e"); setExit(2,3,"up"); setExit(3,5,"east"); setExit(5,6,"ne")
    tempExactMatchTrigger("pins", function()
      assert(addMapMarker("watch",1,{label="WatchPin",color={247,19,193}}))
      assert(addMapMarker("other",5,{label="ReefPin"}))
      assert(addMapPath("trail",{1,2},{color={17,249,123},width=6}))
    end)
    tempExactMatchTrigger("move-pin", function() assert(moveMapMarker("watch",2)) end)
    tempExactMatchTrigger("clear-pins", function()
      assert(removeMapMarker("watch") and removeMapMarker("other") and removeMapPath("trail"))
    end)
    local presses=0
    registerAnonymousEventHandler("sysMapWindowMousePressEvent", function() presses=presses+1 end)
    registerAnonymousEventHandler("sysMapWindowMousePressed", function() send("press "..presses,false) end)
    registerAnonymousEventHandler("mistMapRoomClick", function(_, id, button, view)
      send("click "..id.." "..button.." "..view,false)
    end)
    registerAnonymousEventHandler("mistMapRoomHover", function(_, id, view)
      send("hover "..tostring(id).." "..view,false)
    end)
  `);
  let diagnostics = "", received = "";
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => received += bytes.toString("latin1"));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script,
    "--allow-package-install", art, "--allow-package-install", paint, "--allow-package-install", repaint],
    { stdio: ["ignore", "ignore", "pipe"], env: { ...process.env, MIST_SSH_CONFIG_DIR: config } });
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));

  const page = await browser.newPage({ viewport: { width: 1180, height: 760 } });
  const errors = [], refused = [], drawing = [];
  page.on("pageerror", error => errors.push(error));
  page.on("console", message => {
    if (/Content Security Policy/i.test(message.text())) refused.push(message.text());
    // three.js reports a shader that does not compile only here.
    if (/THREE\.WebGLProgram|Shader Error/.test(message.text())) drawing.push(message.text());
  });
  await page.addInitScript(() => {
    // Capture the actual label positions in canvas pixels, including transforms.
    const fill = CanvasRenderingContext2D.prototype.fillText;
    CanvasRenderingContext2D.prototype.fillText = function (text, x, y, ...rest) {
      if (text === "WatchPin" || text === "ReefPin") {
        const canvas = this.canvas;
        (canvas.pins ??= {})[text] = this.getTransform().transformPoint({ x, y }).x;
      }
      return fill.call(this, text, x, y, ...rest);
    };
    window.violations = [];
    document.addEventListener("securitypolicyviolation", e =>
      window.violations.push(e.violatedDirective + " " + e.blockedURI));
  });
  page.setDefaultTimeout(15000); // software rendering is slow
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
  await page.waitForFunction(() => current?.map?.rooms.some(room => room.id === 1));
  await page.click("#atlas-open");
  await page.getByText("3 rooms · 2 floors", { exact: true }).waitFor();

  const flat = page.locator("#atlas-canvas");
  const solid = page.locator("#atlas-body .map3d");
  const toggle = page.locator("#atlas-3d");
  const library = page.locator('script[src="three.min.js"]');
  const status = () => page.innerText("#atlas-status");
  const detail = () => page.innerText("#atlas-detail b");
  const pressed = () => toggle.getAttribute("aria-pressed");
  const fellBack = async () => {
    await page.getByText(UNAVAILABLE, { exact: true }).waitFor();
    assert.equal(await pressed(), "false");
    assert.equal(await solid.count(), 0);
    assert.ok(await flat.isVisible());
    assert.ok(await toggle.isEnabled());
  };
  const turnOn = async () => {
    await toggle.click();
    await solid.waitFor();
    assert.equal(await pressed(), "true");
    assert.ok(!await flat.isVisible());
  };
  // Two animation frames, so a queued render has reached the screen.
  const settle = () => page.evaluate(() => new Promise(done =>
    requestAnimationFrame(() => requestAnimationFrame(done))));
  // caret:"initial" stops Playwright injecting a style the policy would refuse.
  // Blurred, because the focus outline would be part of the picture.
  const shot = async name => {
    await solid.evaluate(el => el.blur());
    await settle();
    const png = await solid.screenshot({ caret: "initial" });
    if (name && process.env.SHOTS) fs.writeFileSync(path.join(process.env.SHOTS, name + ".png"), png);
    return png.toString("base64");
  };
  // Pixels that differ from an empty corner, without the panel's own edge.
  const painted = data => page.evaluate(async data => {
    const bytes = Uint8Array.from(atob(data), c => c.charCodeAt(0));
    const image = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    const context = new OffscreenCanvas(image.width, image.height).getContext("2d");
    context.drawImage(image, 0, 0);
    const p = context.getImageData(8, 8, image.width - 16, image.height - 16).data;
    let count = 0;
    for (let i = 0; i < p.length; i += 4)
      if (Math.abs(p[i] - p[0]) + Math.abs(p[i + 1] - p[1]) + Math.abs(p[i + 2] - p[2]) > 24) count++;
    return count;
  }, data);
  // Where a world point lands after Home frames these bounds.
  const project = async (bounds, point) => {
    const { width, height } = await solid.boundingBox();
    return page.evaluate(([bounds, point, width, height]) => {
      const c = MapView.frame(MapView.home(), bounds, width / height);
      const camera = new MistThree.PerspectiveCamera(MapView.FOV, width / height);
      camera.up.set(0, 0, 1);
      camera.position.set(...MapView.eye(c));
      camera.lookAt(...c.target);
      camera.updateMatrixWorld();
      const p = new MistThree.Vector3(...point).project(camera);
      return { x: (p.x + 1) / 2 * width, y: (1 - p.y) / 2 * height };
    }, [bounds, point, width, height]);
  };
  const colorsAt = (data, points) => page.evaluate(async ([data, points]) => {
    const image = await createImageBitmap(new Blob([Uint8Array.from(atob(data), c => c.charCodeAt(0))], { type: "image/png" }));
    const context = new OffscreenCanvas(image.width, image.height).getContext("2d");
    context.drawImage(image, 0, 0);
    return points.map(({ x, y }) => [...context.getImageData(x, y, 1, 1).data.slice(0, 3)]);
  }, [data, points]);
  const visible = async name => assert.ok(await painted(await shot(name)) > 100, name + " is blank");

  // Update the open maps from Lua, without a survey refresh.
  const pins = page.locator("#atlas-body canvas.map-pins");
  const sidebar = page.locator("#map");
  const watchX = canvas => canvas.evaluate(el => el.pins?.WatchPin);
  const trail = canvas => canvas.evaluate(el => {
    const pixels = el.getContext("2d").getImageData(0, 0, el.width, el.height).data;
    for (let i = 0; i < pixels.length; i += 4)
      if (pixels[i] === 17 && pixels[i + 1] === 249 && pixels[i + 2] === 123 && pixels[i + 3]) return true;
    return false;
  });
  // On the light ground a path this pale is drawn darker, which map-theme-test.mjs checks.
  await page.emulateMedia({ colorScheme: "dark" });
  socket.write("pins\r\n");
  for (const canvas of [sidebar, flat]) {
    await until(async () => Number.isFinite(await watchX(canvas)));
    assert.ok(await trail(canvas), "missing path on " + canvas);
    assert.equal(await canvas.evaluate(el => el.pins.ReefPin), undefined);
  }
  // The path runs from room to room: test halfway along, on the page.
  const onTrail = async (canvas, point) => {
    const [color] = await colorsAt((await canvas.screenshot()).toString("base64"), [point]);
    assert.deepEqual(color, [17, 249, 123], "the path misses its rooms");
  };
  const extent = await flat.boundingBox();
  await onTrail(flat, { x: extent.width / 2, y: extent.height / 2 });

  // Every press on the map reaches scripts once, whatever the button.
  let presses = 0;
  const press = async (canvas, options) => {
    await canvas.click(options);
    presses++;
    await until(() => received.includes(`press ${presses}\r\n`));
    assert.equal(received.match(/press \d+\r\n/g).length, presses);
  };
  await press(flat, { position: { x: 5, y: 5 } });
  await press(flat, { position: { x: 5, y: 5 }, button: "right" });
  assert.doesNotMatch(received, /click /, "no room under the pointer");

  // Scripts hear which room, and hover only when it changes.
  const heard = line => until(() => received.includes(line + "\r\n"));
  const times = line => received.split(line + "\r\n").length - 1;
  // Fit leaves rooms 1 and 2 either side of the centre.
  const area = await flat.boundingBox();
  const step = Math.min(56, area.width / 4, area.height / 2);
  const pier = { x: area.width / 2 - step, y: area.height / 2 };
  for (const button of ["left", "middle"]) {
    await press(flat, { position: pier, button });
    await heard(`click 1 ${button} atlas`);
  }
  await heard("hover 1 atlas");
  await flat.hover({ position: { x: pier.x + 2, y: pier.y } });
  await pause(300);
  assert.equal(times("hover 1 atlas"), 1);
  await flat.hover({ position: { x: 5, y: 5 } });
  await heard("hover nil atlas");

  // The library costs nothing until the toggle is first used.
  assert.equal(await pressed(), "false");
  assert.equal(await library.count(), 0);

  // A library that fails to load leaves 2D, and the next try loads it.
  await page.route("**/three.min.js", route => route.abort());
  await toggle.click();
  await fellBack();
  assert.equal(await library.count(), 0);
  await page.unroute("**/three.min.js");
  await turnOn();
  assert.equal(await library.count(), 1);
  await visible("coast");

  await pins.waitFor();
  assert.equal(await pins.evaluate(el => getComputedStyle(el).pointerEvents), "none");
  assert.ok(await trail(pins), "missing 3D path");
  await onTrail(solid, await project({ min: [0, 0, 0], max: [2, 0, 0] }, [1, 0, 0]));
  await page.emulateMedia({ colorScheme: "light" });
  const oldX = await watchX(pins);
  assert.ok(Number.isFinite(oldX));
  socket.write("move-pin\r\n");
  await until(async () => (await watchX(pins)) > oldX);
  // The room 2 click below must still reach the room underneath this pin.

  // Camera keys and buttons act on the 3D view; Home frames the floor again.
  await solid.focus();
  await solid.press("Home");
  // Drawn inside the panel, which would clip it.
  assert.equal(await solid.evaluate(el => getComputedStyle(el).outlineOffset), "-2px");
  const framed = await shot();
  for (const key of ["ArrowLeft", "Shift+ArrowLeft", "+"]) {
    await solid.press(key);
    assert.notEqual(await shot(), framed, key);
    // Home frames the floor but keeps the viewing angle.
    if (key === "Shift+ArrowLeft") await solid.press("Shift+ArrowRight");
    await solid.press("Home");
    assert.equal(await shot(), framed, "Home after " + key);
  }
  await page.click("#atlas-in");
  assert.notEqual(await shot(), framed);
  await page.click("#atlas-fit");
  assert.equal(await shot(), framed);

  // Click where room 2 projects, using the camera Home leaves.
  const box = await solid.boundingBox();
  const at = await project({ min: [0, 0, 0], max: [2, 0, 0] }, [2, 0, 0]);
  assert.match(await detail(), /#1 Pier/);
  await press(solid, { position: at });
  await heard("click 2 left atlas");
  await heard("hover 2 atlas");
  const clicks = received.match(/click /g).length;
  await press(solid, { position: { x: 5, y: 5 }, button: "right" });
  // An orbit drag counts for the room it started on.
  await solid.hover({ position: at });
  await page.mouse.down();
  await page.mouse.move(box.x + at.x + 60, box.y + at.y, { steps: 4 });
  await page.mouse.up();
  presses++;
  await heard(`press ${presses}`);
  await until(() => received.match(/click /g).length === clicks + 1);
  assert.equal(times("click 2 left atlas"), 2);
  await solid.press("Home");
  await page.locator("#atlas-detail b").getByText("#2 Arch").waitFor();
  assert.equal(await page.inputValue("#atlas-list"), "2");
  assert.ok(await page.isEnabled("#atlas-previous"));
  assert.ok(await page.isEnabled("#atlas-route"));
  await page.click("#atlas-here");
  await page.locator("#atlas-detail b").getByText("#1 Pier").waitFor();

  // A floor change re-tints the same view.
  await solid.evaluate(el => { el.dataset.kept = "yes"; });
  const ground = await shot();
  await page.selectOption("#atlas-floor", "1");
  const upper = await shot("upper");
  assert.notEqual(upper, ground);
  // Room 3, now in the middle, has its full colour instead of the other floors' grey.
  const [red, green] = await page.evaluate(async data => {
    const image = await createImageBitmap(new Blob([Uint8Array.from(atob(data), c => c.charCodeAt(0))], { type: "image/png" }));
    const context = new OffscreenCanvas(image.width, image.height).getContext("2d");
    context.drawImage(image, 0, 0);
    return context.getImageData(image.width / 2, image.height / 2, 1, 1).data;
  }, upper).then(Object.values);
  assert.ok(red - green > 80, `floor not emphasised: ${red}, ${green}`);
  assert.equal(await solid.getAttribute("data-kept"), "yes");
  assert.equal(await solid.count(), 1);

  // Changing area replaces the rooms in the open view.
  await page.fill("#atlas-query", "reef");
  await page.press("#atlas-query", "Enter");
  await page.waitForFunction(() => document.querySelector("#atlas-matches").options.length === 2);
  await page.selectOption("#atlas-matches", "0");
  await page.locator("#atlas-detail b").getByText("Reef").waitFor();
  assert.equal(await pressed(), "true");
  assert.equal(await solid.getAttribute("data-kept"), "yes");
  await visible("other");
  await until(() => pins.evaluate(el => Number.isFinite(el.pins?.ReefPin)));
  assert.ok(!await trail(pins), "trail from the previous area");

  // A failed survey leaves no old scene behind.
  await page.route("**/atlas", route => route.fulfill({ status: 500, body: "" }));
  await page.click("#atlas-refresh");
  await page.getByText("Map unavailable or changed. Refresh the area.", { exact: true }).waitFor();
  assert.ok(await painted(await shot("failed")) === 0);
  await page.unroute("**/atlas");
  await pins.evaluate(el => { el.pins = {}; });
  await page.click("#atlas-refresh");
  await page.getByText("2 rooms · 1 floor", { exact: true }).waitFor();
  await visible("recovered");
  await until(() => pins.evaluate(el => Number.isFinite(el.pins?.ReefPin)));

  // Package looks, as pixels. This is the only test that compiles the shader.
  await page.fill("#atlas-query", "plinth");
  await page.press("#atlas-query", "Enter");
  await page.waitForFunction(() => document.querySelector("#atlas-matches").options.length === 2);
  await page.selectOption("#atlas-matches", "0");
  await page.locator("#atlas-detail b").getByText("Plinth").waitFor();
  // Undo the earlier turn, so project() knows the camera again.
  await page.mouse.move(box.x + 100, box.y + 40);
  await page.mouse.down();
  await page.mouse.move(box.x + 40, box.y + 40, { steps: 4 });
  await page.mouse.up();
  presses++;
  await heard(`press ${presses}`);
  await solid.press("Home");
  const hall = { min: [0, 0, 0], max: [8, 8, 0] };
  const spots = [];
  for (const point of [[0, 0, 0], [2, 0, 0], [4, 0, 0], [6, 0, 0], [8, 0, 1], [0, 8, 0]])
    spots.push(await project(hall, point));
  const paper = [0, 0, 60];
  const [plinth, lamp, pane, ghost, spire, distant, corner] =
    await colorsAt(await shot("looks"), [...spots, { x: 12, y: 12 }]);
  const saw = JSON.stringify({ plinth, lamp, pane, ghost, spire, distant, corner });
  assert.deepEqual(corner, paper, "background " + saw);
  assert.deepEqual(ghost, paper, "opacity 0 " + saw);
  assert.ok(plinth[0] > 50 && plinth[2] < 10, "color " + saw);
  assert.ok(lamp[0] > plinth[0] + 30, "glow " + saw);
  assert.ok(pane[0] < plinth[0] - 10 && pane[0] > 20 && pane[2] > 20, "opacity " + saw);
  assert.ok(spire[1] > 40 && spire[2] < 10, "a tall cone " + saw);
  await press(solid, { position: spots[3] });
  await heard("click 14 left atlas");
  socket.write("fog rolls in\r\n");
  await heard("foggy");
  await page.click("#atlas-refresh");
  await until(async () => {
    const [near, far] = await colorsAt(await shot("fog"), [spots[0], spots[5]]);
    return Math.abs(near[0] - plinth[0]) < 2 && far[0] < distant[0] - 3 && far[2] > distant[2] + 2;
  });

  // Room models, as pixels: green squares on their red rooms' places.
  socket.write("a ship arrives\r\n");
  await heard("docked");
  await page.fill("#atlas-query", "quay");
  await page.press("#atlas-query", "Enter");
  await page.waitForFunction(() => [...document.querySelector("#atlas-matches").options].some(o => /Quay/.test(o.text)));
  await page.selectOption("#atlas-matches", { index: 1 });
  await page.locator("#atlas-detail b").getByText("Quay").waitFor();
  await solid.press("Home");
  const port = { min: [0, 0, 0], max: [8, 4, 0] };
  const berths = [];
  for (const point of [[0, 0, .375], [2, 0, .375], [0, 4, .625], [4, 4, 1.875],
    [4, 0, .125], [6, 0, .125], [8, 0, .125]]) berths.push(await project(port, point));
  // The model is .9 wide at height .375: 32 is as is, 36 is 1.5 times as big
  // and turned, so its corners point along the axes.
  const inside = [], outside = [];
  for (const [x, y] of [[-1, 0], [1, 0], [0, -1], [0, 1]]) {
    inside.push(await project(port, [2 + x * .41, y * .41, .375]), await project(port, [x * .85, 4 + y * .85, .625]));
    outside.push(await project(port, [2 + x * .5, y * .5, .375]), await project(port, [x, 4 + y, .625]));
  }
  let docked;
  const grass = c => c[1] > 200 && c[0] < 60, brick = c => c[0] > 50 && c[1] < 30;
  try {
    await until(async () => {
      docked = await colorsAt(await shot("models"), berths);
      return docked.slice(0, 3).every(grass);
    });
  } catch { assert.fail("models " + JSON.stringify(docked)); }
  const edges = await colorsAt(await shot("models"), [...inside, ...outside]);
  assert.deepEqual(edges.map(grass), [...inside.map(() => true), ...outside.map(() => false)],
    "a model's place and size " + JSON.stringify(edges));
  assert.ok(docked[3][0] > 100 && docked[3][0] < 250 && docked[3][1] > 250, "another floor fades " + JSON.stringify(docked));
  assert.ok(docked.slice(4).every(brick), "missing, broken and torn stay plain " + JSON.stringify(docked));
  await press(solid, { position: berths[1] });
  await heard("click 32 left atlas");
  await page.click("#atlas-here");
  await page.locator("#atlas-detail b").getByText("#1 Pier").waitFor();

  // Custom lines and labels, as pixels.
  socket.write("a signwriter arrives\r\n");
  await heard("signed");
  await page.fill("#atlas-query", "stile");
  await page.press("#atlas-query", "Enter");
  await page.waitForFunction(() => [...document.querySelector("#atlas-matches").options].some(o => /Stile/.test(o.text)));
  await page.selectOption("#atlas-matches", { index: 1 });
  await page.locator("#atlas-detail b").getByText("Stile").waitFor();
  await solid.press("Home");
  const lane = { min: [0, 0, 0], max: [8, 4, 0] };
  // A line is one pixel wide, so look at the pixels around it too.
  const around = async (picture, point) => {
    const { x, y } = await project(lane, point);
    return colorsAt(picture, [-1, 0, 1].flatMap(dx => [-1, 0, 1].map(dy => ({ x: x + dx, y: y + dy }))));
  };
  const yellow = c => c[0] > 150 && c[1] > 150 && c[2] < 90, teal = c => c[0] < 60 && c[1] > 200 && c[2] > 200;
  const lines = await shot("lines");
  for (const point of [[4, 0, 0], [8, 2, 0], [8, 3.5, 0]])
    assert.ok((await around(lines, point)).some(yellow), "the custom line at " + point);
  assert.ok((await around(lines, [6, 3, 0])).every(c => c.join() === "0,0,60"), "no straight exit as well");
  assert.ok((await around(lines, [2.3, 2.7, -.145])).every(teal), "the label");
  assert.ok((await around(lines, [2.3, 3.3, -.145])).every(c => c.join() === "0,0,60"), "nothing above the label");
  await page.route("**/atlas", route => route.fulfill({ status: 500, body: "" }));
  await page.click("#atlas-refresh");
  await page.getByText("Map unavailable or changed. Refresh the area.", { exact: true }).waitFor();
  assert.equal(await painted(await shot()), 0, "a failed survey leaves no lines or labels");
  await page.unroute("**/atlas");
  await page.click("#atlas-here");
  await page.locator("#atlas-detail b").getByText("#1 Pier").waitFor();

  // Package shaders. Nothing runs, or reaches the page, before the answer.
  const verdicts = [];
  page.on("response", async response => {
    if (response.url().endsWith("/map-shaders") && response.ok()) verdicts.push(await response.json());
  });
  const consent = page.locator("#atlas-shaders"), review = page.locator("#atlas-shader-choices");
  const answer = name => consent.getByRole("button", { name: name + " shaders from Paint", exact: true });
  assert.ok(await consent.isHidden() && await review.isHidden(), "no shaders, no question");
  socket.write("a painter arrives\r\n");
  await heard("painted");
  await page.fill("#atlas-query", "canvas");
  await page.press("#atlas-query", "Enter");
  await page.waitForFunction(() => [...document.querySelector("#atlas-matches").options].some(o => /Canvas/.test(o.text)));
  await page.selectOption("#atlas-matches", { index: 1 });
  await page.locator("#atlas-detail b").getByText("Canvas").waitFor();
  await consent.getByText("“Paint” wants to draw rooms in 3D with its own shaders.", { exact: true }).waitFor();
  if (process.env.SHOTS) await page.screenshot({ caret: "initial", path: path.join(process.env.SHOTS, "consent.png") });
  const studio = async () => {
    // The question takes room from the map, so the places move.
    await solid.press("Home");
    const bounds = { min: [0, 0, 0], max: [8, 2, 0] }, places = [];
    for (const point of [[4, 2, .125], [0, 0, .125], [8, 0, .125], [4, 4, 1.625]]) places.push(await project(bounds, point));
    return colorsAt(await shot("studio"), places);
  };
  const close = (color, wanted) => color.every((v, i) => Math.abs(v - wanted[i]) <= 4);
  const unpainted = async why => {
    const [canvas, clock, smudge] = await studio();
    assert.ok([canvas, clock, smudge].every(brick), why + " " + JSON.stringify([canvas, clock, smudge]));
  };
  await unpainted("plain before an answer");
  assert.deepEqual(verdicts.at(-1).map(v => [v.state, v.source]), Array(3).fill(["ask", undefined]));
  assert.ok(!fs.existsSync(path.join(config, "mist/shaders/allowed.json")));

  await answer("Allow").click();
  await consent.waitFor({ state: "hidden" });
  assert.ok(await review.evaluate(el => el === document.activeElement), "the keyboard stays in the dialog");
  let picture;
  try {
    await until(async () => close((picture = await studio())[0], [188, 188, 255]));
  } catch { assert.fail("place, direction and glow " + JSON.stringify(picture)); }
  assert.ok(close(picture[3], [149, 170, 170]), "another floor fades " + JSON.stringify(picture));
  assert.ok(brick(picture[2]), "a shader that does not compile stays plain " + JSON.stringify(picture));
  for (const lit of [true, false, true]) await until(async () => close((await studio())[1], [0, lit ? 255 : 0, 0]));
  await page.emulateMedia({ reducedMotion: "reduce" });
  await studio();
  const held = await studio();
  await pause(600);
  assert.deepEqual(await studio(), held, "reduced motion");
  await page.emulateMedia({ reducedMotion: null });

  // The answer is kept, outside the profile.
  assert.deepEqual(Object.keys(JSON.parse(fs.readFileSync(path.join(config, "mist/shaders/allowed.json")))), ["Paint"]);
  const refresh = async () => {
    const seen = verdicts.length;
    await page.click("#atlas-refresh");
    await until(() => verdicts.length > seen);
    await settle();
  };
  await refresh();
  assert.ok(await consent.isHidden());
  await until(async () => close((await studio())[0], [188, 188, 255]));

  // A changed file asks again and stays plain meanwhile.
  socket.write("a repaint follows\r\n");
  await heard("repainted");
  await refresh();
  await consent.waitFor();
  assert.deepEqual(verdicts.at(-1).map(v => [v.path, v.state, !!v.source]).sort(),
    [["Paint/broken.frag", "allowed", true], ["Paint/clock.frag", "allowed", true], ["Paint/still.frag", "ask", false]]);
  assert.ok(brick((await studio())[0]), "a changed shader does not run");
  await answer("Allow").click();
  await consent.waitFor({ state: "hidden" });
  await until(async () => close((await studio())[0], [0, 0, 255]));

  // Taking it back.
  await review.click();
  await consent.getByText("“Paint” may draw rooms in 3D with its own shaders.", { exact: true }).waitFor();
  assert.ok(await answer("Allow").isDisabled());
  await answer("Don't allow").click();
  await consent.waitFor({ state: "hidden" });
  await until(async () => brick((await studio())[0]));
  await unpainted("not allowed");
  await refresh();
  assert.ok(await consent.isHidden(), "no is not asked again");
  assert.ok(verdicts.at(-1).every(v => v.state === "denied" && !v.source));

  // A graphics failure with shaders running turns them off for the session.
  await review.click();
  await answer("Allow").click();
  await until(async () => close((await studio())[0], [0, 0, 255]));
  await solid.evaluate(el => el.getContext("webgl2").getExtension("WEBGL_lose_context").loseContext());
  await page.getByText(UNAVAILABLE + " Package shaders are off until Mist is reopened.", { exact: true }).waitFor();
  await turnOn();
  await unpainted("off after a graphics failure");
  await page.click("#atlas-here");
  await page.locator("#atlas-detail b").getByText("#1 Pier").waitFor();
  await until(() => review.isHidden());

  await until(() => trail(pins));
  socket.write("clear-pins\r\n");
  await until(async () => !await trail(pins) && !await trail(sidebar));
  assert.ok(await pins.evaluate(el => {
    const pixels = el.getContext("2d").getImageData(0, 0, el.width, el.height).data;
    return !pixels.some(value => value !== 0);
  }), "stale pins after removal");

  // Labels are edited in 2D only.
  await page.click("#atlas-labels");
  assert.equal(await pressed(), "false");
  assert.equal(await solid.count(), 0);
  assert.ok(await flat.isVisible());
  assert.ok(await toggle.isDisabled());
  await page.click("#atlas-labels");
  assert.ok(await toggle.isEnabled());

  // No WebGL2, then a retry once it is back.
  await page.evaluate(() => {
    window.realContext = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (kind, ...rest) {
      return kind === "webgl2" ? null : window.realContext.call(this, kind, ...rest);
    };
  });
  await toggle.click();
  await fellBack();
  await page.evaluate(() => { HTMLCanvasElement.prototype.getContext = window.realContext; });
  await turnOn();
  await visible("retry");

  // A lost context, then another try.
  await solid.evaluate(el => el.getContext("webgl2").getExtension("WEBGL_lose_context").loseContext());
  await fellBack();
  await turnOn();
  await visible("after-loss");

  // Toggle off.
  await toggle.click();
  assert.equal(await pressed(), "false");
  assert.equal(await solid.count(), 0);
  assert.ok(await flat.isVisible());

  // Closing releases the canvas and its context.
  await turnOn();
  const released = await solid.elementHandle();
  await page.click("#atlas-close");
  await page.locator("#atlas-dialog").waitFor({ state: "hidden" });
  assert.equal(await page.locator(".map3d").count(), 0);
  assert.equal(await page.locator("canvas.map-pins").count(), 0);
  assert.ok(await released.evaluate(el => el.getContext("webgl2").isContextLost()));
  await page.click("#atlas-open");
  await page.getByText("3 rooms · 2 floors", { exact: true }).waitFor();
  assert.equal(await pressed(), "false");
  assert.ok(await flat.isVisible());

  // A route preview from a 3D selection works as it does in 2D.
  await turnOn();
  await page.selectOption("#atlas-list", "2");
  await page.click("#atlas-route");
  await page.locator("#atlas-dialog").waitFor({ state: "hidden" });
  await page.waitForFunction(() => current?.walk?.status === "preview");
  assert.deepEqual(await page.evaluate(() => current.walk.rooms), [1, 2]);

  // The sidebar map is centred on the current room.
  await press(page.locator("#map"));
  await heard("click 1 left map");
  await heard("hover 1 map");
  await page.mouse.move(0, 0);
  await heard("hover nil map");

  // The client refuses these itself during hidden input, whatever the page sends.
  const hovers = received.match(/hover /g).length, before = received.match(/click /g).length;
  socket.write("pins\r\n");
  await page.waitForFunction(() => current.overlay?.markers.length === 2);
  socket.write(Buffer.from([255, 251, 1]));
  await page.waitForFunction(() => current.secret);
  assert.equal(await page.evaluate(() => current.overlay), null, "marker labels during hidden input");
  await page.evaluate(async () => {
    await post({ type: "mappress", click: { room: 1, button: "left", view: "map" } });
    await post({ type: "maphover", room: 1, view: "map" });
  });
  socket.write(Buffer.from([255, 252, 1]));
  await page.waitForFunction(() => !current.secret && current.overlay?.markers.length === 2);
  await page.evaluate(() => post({ type: "mappress" }));
  presses++;
  await heard(`press ${presses}`);
  assert.equal(received.match(/hover /g).length, hovers);
  assert.equal(received.match(/click /g).length, before);

  assert.equal(await library.count(), 1);
  assert.deepEqual(errors, []);
  assert.deepEqual(refused, []);
  assert.deepEqual(drawing, []);
  assert.deepEqual(await page.evaluate(() => window.violations), []);
  console.log("atlas 3d ok");
} finally {
  await browser.close();
  if (child) {
    child.kill();
    if (child.exitCode === null && child.signalCode === null) await once(child, "exit");
  }
  socket?.destroy();
  server.close();
  for (const dir of [home, config]) fs.rmSync(dir, { recursive: true, force: true });
}
