// Floating map views in 3D, in a real browser on software WebGL.
// Set CHROMIUM and MUD_CLIENT as for atlas-3d-test.mjs. SHOTS=/some/dir saves pictures.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

async function until(predicate, what = "") {
  for (let i = 0; i < 200; i++) {
    if (await predicate()) return;
    await pause(50);
  }
  throw Error("Timed out waiting " + what);
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const args = ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"];
let browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true, args });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-views3d-"));
const config = fs.mkdtempSync(path.join(os.tmpdir(), "mud-views3d-config-"));
const server = net.createServer();
let child, socket;
try {
  const script = path.join(home, "areas.lua");
  fs.writeFileSync(script, `
    local coast,isle=addAreaName("Coast"),addAreaName("Isle")
    for id=1,12 do
      addRoom(id,coast); setRoomName(id,"Pier "..id); setRoomCoordinates(id,(id-1)%4*2,math.floor((id-1)/4)*2,0)
      if id%4~=1 then setExit(id-1,id,"e") setExit(id,id-1,"w") end
    end
    addRoom(13,coast); setRoomName(13,"Loft"); setRoomCoordinates(13,0,0,1); setExit(1,13,"up")
    for id=21,24 do addRoom(id,isle); setRoomName(id,"Sand "..id); setRoomCoordinates(id,(id-21)*2,0,0) end
    centerview(1)
    tempExactMatchTrigger("two", function()
      assert(centerview(6,createMapView()) and centerview(22,createMapView()))
    end)
    tempExactMatchTrigger("move", function() centerview(8,1) end)
    tempExactMatchTrigger("grow", function()
      addRoom(14,getRoomArea(8)); setRoomName(14,"Reef"); setRoomCoordinates(14,8,2,0)
    end)
    tempExactMatchTrigger("ids", function() send("ids "..table.concat(getMapViewIds(),","),false) end)
  `);
  let diagnostics = "", received = "";
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => received += bytes.toString("latin1"));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
    { stdio: ["ignore", "ignore", "pipe"], env: { ...process.env, MIST_SSH_CONFIG_DIR: config } });
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
  const url = diagnostics.match(/Console: (\S+)/)[1];
  const errors = [];
  const open = async () => {
    const page = await browser.newPage({ viewport: { width: 1000, height: 760 } });
    page.on("pageerror", error => errors.push(error));
    page.setDefaultTimeout(15000); // software rendering is slow
    await page.addInitScript(() => {
      // Every WebGL context the page makes, so that leaks can be counted.
      window.contexts = [];
      const get = HTMLCanvasElement.prototype.getContext;
      HTMLCanvasElement.prototype.getContext = function (kind, ...rest) {
        const context = get.call(this, kind, ...rest);
        if (/webgl/.test(kind) && context && !contexts.includes(context)) contexts.push(context);
        return context;
      };
    });
    await page.goto(url);
    await page.waitForFunction(() => connected && current?.map?.rooms.some(room => room.id === 1));
    return page;
  };
  let page = await open();
  const shot = async name => {
    if (process.env.SHOTS) await page.screenshot({ path: path.join(process.env.SHOTS, name + ".png") });
  };
  const live = () => page.evaluate(() => contexts.filter(context => !context.isContextLost()).length);
  const state = id => page.evaluate(id => {
    const view = viewPanels.get(id);
    return view && { solid: !!view.solid, target: view.solid?.cameraState.target, distance: view.solid?.cameraState.distance,
      rooms: view.survey?.rooms.length, note: view.note.textContent };
  }, id);
  const panel = id => page.locator(`#floating-maps > [data-view="${id}"]`);
  const solid = id => panel(id).locator(".map3d");
  const toggle = id => panel(id).locator(".view-solid");

  const left = async id => {
    const head = await panel(id).locator(".view-title").boundingBox();
    await page.mouse.move(head.x + 10, head.y + 10);
    await page.mouse.down();
    await page.mouse.move(head.x - 410, head.y + 10);
    await page.mouse.up();
  };

  // Views float while the sidebar stays closed.
  assert.ok(await page.locator("#side").isHidden());
  socket.write("two\r\n");
  await panel(2).waitFor();
  assert.ok(await panel(1).isVisible());
  assert.equal(await toggle(1).getAttribute("aria-pressed"), "false");
  assert.equal(await live(), 0);
  // Side by side, so that neither covers the other's buttons.
  await left(2);
  await toggle(1).click();
  await solid(1).waitFor();
  assert.equal(await toggle(1).getAttribute("aria-pressed"), "true");
  assert.equal(await solid(2).count(), 0, "each view has its own 3D button");
  await toggle(2).click();
  await solid(2).waitFor();
  assert.equal(await live(), 2);
  assert.equal((await state(1)).rooms, 13);
  assert.equal((await state(2)).rooms, 4);
  // The picture has more than its background.
  await pause(300);
  const colours = await page.evaluate(async data => {
    const image = await createImageBitmap(await (await new Response(Uint8Array.from(atob(data), c => c.charCodeAt(0)))).blob());
    const context = new OffscreenCanvas(image.width, image.height).getContext("2d");
    context.drawImage(image, 0, 0);
    return new Set(new Uint32Array(context.getImageData(0, 0, image.width, image.height).data.buffer)).size;
  }, (await solid(2).screenshot()).toString("base64"));
  assert.ok(colours > 20, "the 3D map is blank");
  await shot("views-3d-1000");

  // It follows the view's centre and zoom, and picks up new rooms.
  const before = await state(1);
  socket.write("move\r\n");
  await until(async () => (await state(1)).target[0] !== before.target[0], "for the centre");
  await panel(1).locator('[data-camera="in"]').click();
  await until(async () => (await state(1)).distance < before.distance, "for the zoom");
  socket.write("grow\r\n");
  await until(async () => (await state(1)).rooms === 14, "for the new room");
  assert.equal(await live(), 2);

  // It fits its window when that is resized, and at a narrow size.
  const wide = await solid(1).boundingBox();
  await panel(1).locator(".view-size").press("ArrowLeft");
  await until(async () => Math.abs((await solid(1).boundingBox()).width - wide.width + 20) < 2, "for the new size");
  await page.setViewportSize({ width: 360, height: 640 });
  await until(async () => {
    const box = await panel(2).boundingBox();
    return box.x >= 0 && box.x + box.width <= 361 && box.y + box.height <= 641;
  }, "for a narrow window");
  await pause(300);
  await shot("views-3d-360");
  await page.setViewportSize({ width: 1000, height: 760 });

  // Docked and folded, a view gives its 3D context back.
  await panel(2).locator(".view-dock").click();
  await left(1); // off the sidebar
  const docked = page.locator('#extra-maps > [data-view="2"]');
  await docked.locator(".map3d").waitFor();
  await pause(300);
  await shot("views-docked-1000");
  assert.ok(Math.abs((await docked.locator(".map3d").boundingBox()).y - (await docked.locator(".view-stage").boundingBox()).y) < 1,
    "the docked 3D map fills its place");
  const look = locator => locator.evaluate(button => [button.ariaPressed, getComputedStyle(button).color]);
  assert.deepEqual(await look(docked.locator(".view-solid")), await look(toggle(1)));
  await docked.locator(".view-fold").click();
  await until(async () => await live() === 1, "for the folded view's context");
  await docked.locator(".view-fold").click();
  await docked.locator(".map3d").waitFor();
  // Off, it is the 2D map again.
  await docked.locator(".view-solid").click();
  assert.equal(await docked.locator(".map3d").count(), 0);
  assert.ok(await docked.locator("canvas").isVisible());
  assert.equal(await live(), 1);

  // A hidden prompt stops the camera and closing, not the window's own buttons.
  socket.write(Buffer.from([255, 251, 1]));
  await page.waitForFunction(() => current.secret);
  assert.ok(await panel(1).locator('[data-camera="reset"]').isDisabled());
  assert.ok(await panel(1).locator(".view-close").isDisabled());
  for (const name of ["move", "size", "solid", "dock"]) assert.ok(await panel(1).locator(".view-" + name).isEnabled(), name);
  socket.write(Buffer.from([255, 252, 1]));
  await page.waitForFunction(() => !current.secret);

  // Closing one is closing it for scripts too.
  await panel(1).locator(".view-close").click();
  await panel(1).waitFor({ state: "detached" });
  assert.equal(await live(), 0);
  socket.write("ids\r\n");
  await until(() => received.includes("ids 2\r\n"), "for the open views");
  await page.close();

  // No WebGL at all: the 2D map stays, with a message.
  await browser.close();
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true,
    args: ["--disable-gpu", "--disable-3d-apis"] });
  page = await open();
  await panel(2).waitFor();
  await toggle(2).click();
  await until(async () => (await state(2)).note === "3D view unavailable. Showing the 2D map.", "for the message");
  assert.equal(await toggle(2).getAttribute("aria-pressed"), "false");
  assert.equal(await solid(2).count(), 0);
  assert.equal(await panel(2).locator("canvas").evaluate(canvas => getComputedStyle(canvas).visibility), "visible");
  assert.deepEqual(errors, []);
  console.log("views 3d ok");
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
