// The map inside a script's window, and the map window from openMapWidget.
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

async function until(predicate, what) {
  for (const end = performance.now() + 8000; performance.now() < end;) {
    if (await predicate()) return;
    await pause(50);
  }
  throw Error("Timed out waiting for " + what);
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-console-"));
const server = net.createServer();
let child;
try {
  const script = path.join(home, "map.lua");
  fs.writeFileSync(script,`
    local area=addAreaName("Coast")
    addRoom(1,area); setRoomName(1,"Pier"); centerview(1)
    addRoom(2,area); setRoomName(2,"Market"); setRoomCoordinates(2,1,0,0)
    setExit(1,2,"e"); setExit(2,1,"w")
    openUserWindow("deck",false,false,"f")
    moveWindow("deck",20,30); resizeWindow("deck",400,300)
    createLabel("deck","under",0,0,400,300,true)
    assert(createMapper("deck",40,20,300,200))
    createLabel("deck","over",0,0,60,40,true)
    for _,name in ipairs{"under","over"} do setLabelClickCallback(name,function() end) end
    local function on(line,f) tempExactMatchTrigger(line,f) end
    on("hide deck",function() hideWindow("deck") end)
    on("show deck",function() showWindow("deck") end)
    on("open map",function() deleteMiniConsole("deck"); tempTimer(0.1,function()
      assert(openMapWidget(500,60,300,240)); setMapWindowTitle("Coast map") end) end)
    on("close map",function() closeMapWidget() end)
    on("again",function() openMapWidget() end)
    on("where",function() send("at "..table.concat({getMapWidgetGeometry()}," "),false) end)
    on("dock another",function() openUserWindow("notes",false,false,"left") end)
  `);
  let socket, diagnostics="", received="";
  server.on("connection", peer => {
    socket = peer;
    peer.on("error",()=>{});
    peer.on("data", bytes => received += bytes.toString("latin1"));
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  child = spawn(binary, ["127.0.0.1",String(server.address().port),"--web","--home",home,"--script",script],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics), "the client");
  const page = await browser.newPage({viewport:{width:1180,height:760}});
  const errors = [];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(6000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const say = line => socket.write(line+"\r\n");
  const shot = async (target, name) => {
    if (process.env.SHOTS) await target.screenshot({path:path.join(process.env.SHOTS,name+".png")});
  };
  const box = async locator => {
    const {x,y,width,height} = await locator.boundingBox();
    return [x,y,width,height].map(Math.round);
  };
  const drawn = canvas => canvas.evaluate(c => {
    const data = c.getContext("2d").getImageData(0,0,c.width,c.height).data;
    return c.width > 0 && data.some((n,i) => i % 4 === 3 && n);
  });
  const topAt = (x, y) => page.evaluate(([x,y]) => {
    const target = document.elementFromPoint(x,y);
    return target.closest(".label")?.dataset.name ?? target.id;
  }, [x,y]);

  // Inside the script's window: at its place, between the labels around it.
  const deck = page.locator("#panels .userwindow[data-name=deck]");
  const map = deck.locator("#embedded-map");
  await map.waitFor();
  const frame = await box(deck);
  assert.deepEqual(await box(map),[frame[0]+40,frame[1]+30+20,300,200]);
  assert.ok(await drawn(map));
  await shot(page,"in-window");
  assert.equal(await topAt(frame[0]+50,frame[1]+60),"over");
  assert.equal(await topAt(frame[0]+200,frame[1]+150),"embedded-map");
  // Dragging the window takes the map along.
  const title = deck.locator(".panel-bar strong");
  const [tx,ty] = await box(title);
  await page.mouse.move(tx+20,ty+10);
  await page.mouse.down();
  await page.mouse.move(tx+120,ty+60,{steps:4});
  await page.mouse.up();
  await until(async () => (await box(map))[0] === frame[0]+140, "the map to follow its window");
  // A click walks.
  const walk = async (canvas, mouse) => {
    const steps = () => received.match(/(^|\W)e(ast)?\r\n/g)?.length ?? 0, had = steps();
    const [x,y,w,h] = await box(canvas);
    await mouse.click(x+w/2+Math.min(w,h)/10,y+h/2);
    await until(() => steps() > had, "a step, not " + JSON.stringify(received.slice(-80)) + await canvas.getAttribute("title"));
  };
  say("hide deck");
  await until(async () => !await page.locator("#embedded-map").isVisible(), "the map to hide");
  say("show deck");
  await map.waitFor();
  await until(() => drawn(map), "the map to return");

  // The map window opens where the script says, with its title.
  say("open map");
  const win = page.locator("#panels .userwindow[aria-label='Coast map']");
  const inner = win.locator("#embedded-map");
  await inner.waitFor();
  await until(() => drawn(inner), "the map window's map");
  const area = await box(page.locator("#workspace"));
  assert.deepEqual(await box(win),[area[0]+500,area[1]+60,300,270]);
  assert.deepEqual(await box(inner),[area[0]+500,area[1]+90,300,240]);
  assert.ok(!await win.locator(".miniconsole").isVisible());
  await shot(page,"map-window");
  assert.ok(await page.locator("#hide-package-map").evaluate(b => b.hidden));
  await walk(inner,page.mouse);

  // Resizing by its corner redraws the map at its new size and tells the script.
  const grip = await box(win.locator(".panel-scale"));
  await page.mouse.move(grip[0]+7,grip[1]+7);
  await page.mouse.down();
  await page.mouse.move(grip[0]+67,grip[1]+47,{steps:4});
  // At once, not with the next update from the client.
  assert.deepEqual(await inner.evaluate(async c => {
    for (let i = 0; i < 3; i++) await new Promise(requestAnimationFrame);
    return [c.clientWidth, c.width];
  }), [360, 360], "a redraw during the drag");
  await page.mouse.up();
  await until(() => { say("where"); return received.includes("at 500 60 360 280"); }, "the script to see the size");
  // Docked, it pushes the log aside.
  await win.locator("select").selectOption("left");
  await until(async () => (await box(win))[0] === area[0] && (await box(page.locator("#surface")))[0] > area[0], "the dock");
  // As a tab behind another window, it is not in the way; in front, it is drawn.
  say("dock another");
  await page.locator(".panel-strip button", {hasText:"Tabs"}).click();
  await page.locator(".panel-strip [role=tab]", {hasText:"notes"}).click();
  assert.ok(!await inner.isVisible());
  await page.locator(".panel-strip [role=tab]", {hasText:"Coast map"}).click();
  assert.ok(await inner.isVisible() && await drawn(inner));
  await page.locator(".panel-strip button", {hasText:"Split"}).click();
  // Console only hides it and gives the sidebar its map back.
  await page.locator("#menu-console").evaluate(button=>button.click());
  assert.ok(!await inner.isVisible());
  assert.ok(await page.locator("#chart").evaluate(c => !c.hidden));
  await page.locator("#menu-console").evaluate(button=>button.click());
  assert.ok(await inner.isVisible());

  // Out of the page and back.
  const [popup] = await Promise.all([page.waitForEvent("popup"), win.locator("select").selectOption("own")]);
  popup.on("pageerror", error => errors.push(error));
  const outside = popup.locator("#embedded-map");
  await outside.waitFor();
  await until(async () => await drawn(outside) && await outside.evaluate(c => c.clientWidth === innerWidth), "the map outside");
  await shot(popup,"own-window");
  await walk(outside,popup.mouse);
  assert.equal(await page.locator("#embedded-map").count(),0);
  await popup.setViewportSize({width:640,height:420});
  await until(() => outside.evaluate(c => c.width === Math.round(640*devicePixelRatio)), "a redraw outside");
  await popup.locator("select").selectOption("own");
  await inner.waitFor();
  await until(() => drawn(inner), "the map back in the page");

  // The close button hides it from the script too. The menu opens it again.
  await win.locator(".panel-bar button").click();
  await win.waitFor({state:"detached"});
  assert.equal(await page.locator("#embedded-map").count(),1,"the canvas outlives its window");
  await page.click("#window-menu summary");
  await page.locator("#panel-choices button", {hasText:"Coast map"}).click();
  await inner.waitFor();
  say("close map");
  await win.waitFor({state:"detached"});
  say("again");
  await inner.waitFor();
  await until(() => drawn(inner), "the reopened map");
  assert.deepEqual(errors,[]);
  console.log("Map inside a script window; map window place, title, resize, dock, tabs, own window, close and reopen passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true,force:true});
}
