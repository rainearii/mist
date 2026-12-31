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
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-console-"));
const server = net.createServer();
let child;
try {
  const script = path.join(home, "areas.lua");
  const pin=Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgOPH/PwAFWgLHc/U9VAAAAABJRU5ErkJggg==","base64");
  fs.writeFileSync(path.join(home,"pin.png"),pin);
  fs.writeFileSync(script,`
    local area=addAreaName("Coast")
    addRoom(1,area); setRoomName(1,"Pier"); centerview(1)
    addRoom(3,area); setRoomName(3,"Lookout"); setRoomCoordinates(3,2,1,1); setExit(1,3,"up")
    assert(setConfig("show3dMapView",true))
    assert(setMapPerspective(0.6,45,270))
    addRoom(5,area); setRoomName(5,"Cloud deck"); setRoomCoordinates(5,5,-2,2); setExit(3,5,"up")
    tempExactMatchTrigger("wider",function() assert(setMapPerspective(2,45,270)) end)
    tempExactMatchTrigger("basement",function()
      addRoom(6,area); setRoomName(6,"Cellar"); setRoomCoordinates(6,-2,1,-1); setExit(1,6,"down")
    end)
    setRoomEnv(1,301)
    assert(setMapEnvironmentKit(301,"water"))
    tempExactMatchTrigger("forest",function() assert(setMapEnvironmentKit(301,"forest")) end)
    tempExactMatchTrigger("tiles on",function() assert(setConfig("mistTerrainTiles",true)) end)
    tempExactMatchTrigger("tiles off",function() assert(setConfig("mistTerrainTiles",false)) end)
    tempExactMatchTrigger("rotate",function() assert(shiftMapPerspective(0,90,0)) end)
    local other=addAreaName("Desert")
    addRoom(2,other); setRoomCoordinates(2,20,13,2); setRoomName(2,"Oasis")
    setExit(2,1,"s")
    addRoom(4,other); setRoomCoordinates(4,23,13,2); setExit(2,4,"e")
    assert(createMapLabel(other,"Dunes",17,16,2,255,255,255,15,35,45)>=0)
    assert(createMapLabel(other,"Wrong floor",18,15,1,255,255,255,15,35,45)>=0)
    assert(createMapImageLabel(other,"pin.png",18,11,2,1,1,30,true))
    tempExactMatchTrigger("return",function() setExit(4,2,"w") end)
    local id=assert(createMapView(other))
    assert(setMapZoom(15,0,id))
    tempExactMatchTrigger("watch",function()
      if getMapZoom(0,id)==20 and getMapViewInfo(id).centeredRoomId==1 and getPlayerRoom()==1 then
        assert(centerview(2,id))
      end
    end)
    tempExactMatchTrigger("here",function() assert(centerview(1)) end)
    tempExactMatchTrigger("jetty",function()
      addRoom(7,area); setRoomName(7,"Jetty"); setRoomCoordinates(7,2,0,0); assert(centerview(7,id))
    end)
    tempExactMatchTrigger("buoy",function() addRoom(8,area); setRoomCoordinates(8,14,0,0) end)
    tempExactMatchTrigger("move",function() assert(centerview(1,id)) end)
    tempExactMatchTrigger("close",function() assert(closeMapView(id)) end)
  `);
  let socket, diagnostics="", received="";
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => received += bytes.toString());
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  child = spawn(binary, ["127.0.0.1",String(server.address().port),"--web","--home",home,"--script",script],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
  const page=await browser.newPage({viewport:{width:1180,height:760}});
  const errors=[];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  // The flat drawing, used without WebGL2. perspective-3d-test.mjs has the solid one.
  await page.route("**/three.min.js", route => route.abort());
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
  // Out of the way until its own tests.
  await page.locator(".view-dock").click();
  const perspective=page.locator("#perspective canvas[role=img]");
  await perspective.waitFor();
  assert.match(await perspective.getAttribute("aria-label"), /2 rooms, tilt 45°, azimuth 270°/);
  assert.match(await perspective.getAttribute("aria-label"), /current terrain water/);
  const water = await perspective.evaluate(c=>c.toDataURL());
  // Exercise both cameras independently of the server-side source filters.
  const observed = await page.evaluate(() => {
    const scene = current.map.perspective;
    const canvas = document.querySelector("#perspective canvas[role=img]");
    const hint = { id: scene.rooms[0].id, kit: "forest" };
    const preview = { ...current.map, perspective: { ...scene, liveTerrain: hint } };
    drawPerspective(preview);
    const live = canvas.toDataURL();
    const label = canvas.getAttribute("aria-label");
    preview.perspective.tiles = true;
    drawPerspective(preview);
    const tile = document.querySelector(".tile-location").textContent;
    drawPerspective(current.map);
    return { live, label, tile, restored: canvas.toDataURL() };
  });
  assert.match(observed.label, /current terrain forest \(live\)/);
  assert.match(observed.tile, /forest \(live\)/);
  assert.notEqual(observed.live, water);
  assert.equal(observed.restored, water);
  socket.write("forest\r\n");
  await until(async()=> (await perspective.getAttribute("aria-label")).includes("current terrain forest"));
  const first = await perspective.evaluate(c=>c.toDataURL());
  assert.notEqual(first,water);
  const camera = page.getByRole("group",{name:"Perspective camera"});
  await camera.getByRole("button",{name:"Rotate right"}).click();
  await perspective.press("ArrowUp");
  await perspective.press("+");
  assert.match(await perspective.getAttribute("aria-label"), /tilt 35°, azimuth 285°, roll 0°, zoom 119%/);
  assert.notEqual(await perspective.evaluate(c=>c.toDataURL()),first);
  await perspective.press("Home");
  assert.equal(await perspective.evaluate(c=>c.toDataURL()),first);
  await perspective.press("ArrowLeft");
  assert.match(await perspective.getAttribute("aria-label"), /azimuth 255°/);
  assert.equal(received,"");
  // A Lua camera update replaces local inspection angles.

  socket.write("rotate\r\n");
  await until(async()=> (await perspective.getAttribute("aria-label")).includes("azimuth 0°"));
  assert.notEqual(await perspective.evaluate(c=>c.toDataURL()),first);
  socket.write("wider\r\n");
  await until(async()=> (await perspective.getAttribute("aria-label")).includes("3 rooms"));
  assert.match(await page.locator("#perspective summary").innerText(), /3 floors/);
  const floors = page.getByRole("group",{name:"Show floors"});
  const above = floors.getByLabel("Above"), below = floors.getByLabel("Below");
  assert.ok(await above.isChecked() && await below.isChecked());
  await above.press("Space");
  assert.match(await perspective.getAttribute("aria-label"), /1 room, tilt/);
  assert.match(await page.locator("#perspective summary").innerText(), /1 of 3 floors/);
  socket.write("tiles on\r\n");
  const tiles=page.locator("#terrain-canvas");
  await tiles.waitFor();
  assert.ok(await floors.isHidden());
  assert.ok(await camera.isHidden());
  assert.match(await page.locator("#perspective summary").innerText(), /3 floors/);
  assert.match(await tiles.getAttribute("aria-label"), /Coast, terrain, floor 0, 1 rooms, north northeast/);
  assert.match(await page.locator(".tile-location").innerText(), /Pier.*forest.*301/);
  const controls=page.locator(".tile-actions");
  await controls.getByRole("button",{name:"Rotate right"}).click();
  assert.match(await tiles.getAttribute("aria-label"), /north southeast/);
  const stairs=controls.getByRole("button",{name:"Preview stair landings"});
  const preview=page.getByRole("dialog",{name:"Stair landing preview"});
  await stairs.click();
  await preview.waitFor();
  assert.match(await preview.innerText(),/Lookout #3/);
  assert.ok(await preview.locator("canvas").evaluate(c => c.getContext("2d").getImageData(280,176,1,1).data[3]===255));
  await preview.getByText("View Z 1").click();
  assert.match(await page.locator(".tile-location").innerText(),/Lookout.*#3/);
  await stairs.click();
  assert.match(await preview.innerText(),/Pier #1/);
  await preview.getByRole("button",{name:"Next landing"}).press("Enter");
  assert.match(await preview.innerText(),/Cloud deck #5/);
  await preview.getByText("Cancel").click();
  assert.equal(received,"");
  await controls.getByLabel("View floor").selectOption("1");
  assert.match(await tiles.getAttribute("aria-label"), /floor 1/);
  await controls.getByRole("button",{name:"Expand terrain map"}).click();
  await page.locator("dialog[open] #terrain-canvas").waitFor();
  await controls.getByRole("button",{name:"Fit current floor"}).click();
  assert.match(await tiles.getAttribute("aria-label"), /floor 0, .*north northeast/);
  const rect=await tiles.boundingBox();
  await tiles.click({position:{x:rect.width/2,y:rect.height/2+13}});
  await preview.waitFor();
  assert.match(await preview.innerText(),/Lookout #3/);
  await page.keyboard.press("Escape");
  await preview.waitFor({state:"hidden"});
  await controls.getByRole("button",{name:"Close terrain map"}).click();
  await page.locator("#perspective #terrain-canvas").waitFor();
  socket.write("tiles off\r\n");
  await tiles.waitFor({state:"detached"});
  await perspective.waitFor();
  assert.ok(!await above.isChecked());
  socket.write("basement\r\n");
  await until(async()=> (await page.locator("#perspective summary").innerText()).includes("2 of 4 floors"));
  const frame = () => perspective.evaluate(c=>c.toDataURL());
  const withCellar = await frame();
  await below.uncheck();
  assert.match(await perspective.getAttribute("aria-label"), /1 room, tilt/);
  const isolated = await frame();
  assert.notEqual(isolated,withCellar);
  await above.check();
  assert.match(await perspective.getAttribute("aria-label"), /3 rooms, tilt/);
  assert.notEqual(await frame(),isolated);
  await below.check();
  assert.match(await perspective.getAttribute("aria-label"), /4 rooms, tilt/);
  await above.uncheck();
  assert.equal(await frame(),withCellar);
  await above.check();
  assert.equal(received,"");
  // The live controls preview the values that Save will write to this profile.
  await perspective.press("ArrowLeft");
  await perspective.press("ArrowUp");
  await perspective.press("+");
  await below.uncheck();
  await page.click("#options-menu summary");
  await page.click("#display-open");
  await page.click("#pref-map");
  const prefAbove = page.locator('#display [name="above"]');
  const prefBelow = page.locator('#display [name="below"]');
  assert.ok(await prefAbove.isChecked() && !await prefBelow.isChecked());
  const angle=page.locator('[name="cameraAzimuth"]');
  const tilt=page.locator('[name="cameraTilt"]');
  assert.equal(await angle.inputValue(),"255");
  assert.equal(await tilt.inputValue(),"35");
  const zoom=page.locator('[name="cameraZoom"]');
  assert.equal(await zoom.inputValue(),"1");
  await page.click("#camera-defaults");
  assert.equal(await zoom.inputValue(),"0");
  await zoom.selectOption("4");
  assert.equal(await angle.inputValue(),"270");
  assert.equal(await tilt.inputValue(),"41");
  await angle.fill("90");
  await tilt.fill("30");
  await page.fill('[name="cameraRoll"]',"15");
  await page.fill('[name="cameraDistance"]',"2");
  await prefAbove.uncheck();
  // The client allows six seconds for the save. The default five-second
  // UI wait can expire after the file is written but before HTTP completion.
  const [savedResponse] = await Promise.all([
    page.waitForResponse(r=>r.url().endsWith("/display") && r.request().method()==="POST",{timeout:8000}),
    page.click("#display-save"),
  ]);
  assert.equal(savedResponse.status(),204);
  await page.waitForSelector("#display",{state:"hidden"});
  const saved = JSON.parse(fs.readFileSync(path.join(home,"display.json"),"utf8"));
  assert.equal(saved.interface.cameraZoom,4);
  assert.equal(saved.map.above,false);
  assert.equal(saved.map.below,false);
  assert.deepEqual(saved.map.camera,[2,30,90,15]);
  await until(async()=> (await perspective.getAttribute("aria-label")).includes("tilt 30°, azimuth 90°, roll 15°"));
  await perspective.press("ArrowRight");
  await perspective.press("-");
  await perspective.press("Home");
  assert.match(await perspective.getAttribute("aria-label"),/zoom 200%/);
  assert.match(await perspective.getAttribute("aria-label"),/azimuth 90°/);
  assert.ok(!await above.isChecked() && !await below.isChecked());
  assert.match(await perspective.getAttribute("aria-label"), /1 room, tilt/);
  assert.equal(received,"");
  const panel=page.locator("[data-view]");
  const canvas=panel.locator("canvas");
  await canvas.waitFor();
  assert.match(await canvas.getAttribute("aria-label"),/Centred room .*Oasis/);
  const description=await canvas.getAttribute("aria-label");
  assert.match(description,/Dunes/);
  assert.match(description,/south → Coast, floor 0/);
  assert.match(await page.locator("#map").getAttribute("aria-label"),/up → floor 1/);
  assert.match(description,/One-way exit to #4/);
  assert.doesNotMatch(description,/Wrong floor/);
  const playerMap=page.locator("#map");
  assert.doesNotMatch(await playerMap.getAttribute("aria-label"),/Dunes|Map image/);
  await until(async()=>canvas.evaluate(c=>{
    const pixels=c.getContext("2d").getImageData(0,0,c.width,c.height).data;
    for(let i=0;i<pixels.length;i+=4)
      if(pixels[i]===0 && pixels[i+1]===200 && pixels[i+2]===255 && pixels[i+3]===255) return true;
    return false;
  }));
  const before=await canvas.evaluate(c=>c.toDataURL());
  socket.write("return\r\n");
  await until(async()=>!(await canvas.getAttribute("aria-label")).includes("One-way"));
  assert.notEqual(await canvas.evaluate(c=>c.toDataURL()),before);
  assert.equal(await page.locator("#room").textContent(),"Pier");
  assert.ok(await canvas.evaluate(c=>c.getContext("2d").getImageData(c.width/2,c.height/2,1,1).data[3]>0));
  const control = action => panel.locator('[data-camera="'+action+'"]');
  assert.equal(await control("reset").innerText(),"133%");
  const prior = await canvas.evaluate(c=>c.toDataURL());
  await control("in").click();
  await until(async()=>await control("reset").innerText()==="158%");
  assert.notEqual(await canvas.evaluate(c=>c.toDataURL()),prior);
  await control("out").click();
  await until(async()=>await control("reset").innerText()==="133%");
  await control("reset").click();
  await until(async()=>await control("reset").innerText()==="100%");
  // The area list and the floor buttons.
  const label = () => canvas.getAttribute("aria-label");
  const shows = text => until(async()=>(await label()).includes(text));
  const areas = panel.getByLabel("Area in view 1");
  const selected = () => areas.evaluate(s=>s.selectedOptions[0]?.text);
  assert.deepEqual(await areas.locator("option").allInnerTexts(),["Coast","Desert"]);
  assert.equal(await selected(),"Desert");
  assert.ok(await control("above").isDisabled() && await control("below").isDisabled());
  const hasDot = () => canvas.evaluate(c=>{
    const pixels=c.getContext("2d").getImageData(0,0,c.width,c.height).data;
    for(let i=0;i<pixels.length;i+=4)
      if(pixels[i]===255 && pixels[i+1]===90 && pixels[i+2]===79 && pixels[i+3]===255) return true;
    return false;
  });
  assert.doesNotMatch(await label(),/You are/);
  assert.ok(!await hasDot());
  await areas.selectOption("Coast");
  await shows("Pier");
  // The script placed the player before connecting, so it is an old location.
  assert.match(await label(),/Your last known location/);
  socket.write("here\r\n");
  await shows("You are here");
  assert.equal(await selected(),"Coast");
  await control("above").click();
  await shows("Lookout");
  assert.doesNotMatch(await label(),/You are/);
  await control("above").click();
  await shows("Cloud deck");
  assert.ok(await control("above").isDisabled() && await control("below").isEnabled());
  await areas.selectOption("Desert");
  await shows("Oasis");
  await areas.selectOption("Coast");
  await shows("Pier");
  await control("below").click();
  await shows("Cellar");
  assert.ok(await control("below").isDisabled() && await control("above").isEnabled());
  // The player's room is marked when the view is centred elsewhere.
  socket.write("jetty\r\n");
  await shows("Jetty");
  assert.match(await label(),/You are at Pier/);
  assert.ok(await hasDot());
  // Zooming out draws rooms further away.
  const paint = () => canvas.evaluate(c=>c.toDataURL());
  const reach = () => page.evaluate(() => {
    const chart=current.views[0].chart;
    return [chart.range,chart.rooms.some(r=>r.id===8)];
  });
  for (const zoom of ["75%","50%","25%"]) {
    await control("out").click();
    await until(async()=>await control("reset").innerText()===zoom);
  }
  assert.deepEqual(await reach(),[16,false]);
  const empty = await paint();
  socket.write("buoy\r\n");
  await until(async()=>(await reach())[1]);
  await until(async()=>await paint()!==empty);
  await control("reset").click();
  await until(async()=>await control("reset").innerText()==="100%");
  assert.deepEqual(await reach(),[4,false]);
  await areas.selectOption("Desert");
  await shows("Oasis");
  assert.equal(await control("reset").innerText(),"133%");
  await control("reset").click();
  await until(async()=>await control("reset").innerText()==="100%");
  await control("player").click();
  await shows("Pier");
  socket.write("watch\r\n");
  await until(async()=> (await canvas.getAttribute("aria-label")).includes("Oasis"));
  assert.equal(await page.locator("#room").textContent(),"Pier");
  await panel.locator(".view-dock").click();
  // The view floats first, inside the window and below the menus.
  const box = () => panel.boundingBox();
  const near = (a,b) => Math.abs(a-b) < 2;
  const within = async () => {
    const b = await box(), {width,height} = page.viewportSize();
    const bar = await page.locator("#menubar").boundingBox();
    return b.x>=0 && b.y>=bar.y+bar.height-1 && b.x+b.width<=width+1 && b.y+b.height<=height+1;
  };
  const drag = async (target,dx,dy) => {
    const b = await target.boundingBox(), x=b.x+b.width/2, y=b.y+b.height/2;
    await page.mouse.move(x,y);
    await page.mouse.down();
    await page.mouse.move(x+dx/2,y+dy/2);
    await page.mouse.move(x+dx,y+dy);
    await page.mouse.up();
  };
  const tool = name => panel.locator(".view-"+name);
  assert.equal(await page.locator("#floating-maps > section[data-view]").count(),1);
  assert.ok(await within());
  const start = await box();
  await drag(tool("title"),-60,40);
  let now = await box();
  assert.ok(near(now.x,start.x-60) && near(now.y,start.y+40) && near(now.width,start.width),"drag moves the view");
  await drag(tool("size"),50,-30);
  assert.ok(near((await box()).width,now.width+50) && near((await box()).height,now.height-30) && near((await box()).x,now.x),"drag resizes the view");
  now = await box();
  await tool("move").press("ArrowLeft");
  await tool("move").press("ArrowDown");
  assert.ok(near((await box()).x,now.x-20) && near((await box()).y,now.y+20),"arrow keys move the view");
  await tool("size").press("ArrowRight");
  await tool("size").press("ArrowUp");
  assert.ok(near((await box()).width,now.width+20) && near((await box()).height,now.height-20),"arrow keys resize the view");
  await drag(tool("move"),-3000,-3000);
  assert.ok(await within() && near((await box()).x,0),"a view stops at the window edge");
  await drag(tool("move"),3000,3000);
  assert.ok(await within(),"a view stays in the window");
  const size = page.viewportSize();
  await page.setViewportSize({width:360,height:640});
  await until(within);
  if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"views-360.png")});
  await page.setViewportSize(size);
  // The game keeps its shortcuts and its command line.
  await page.keyboard.press("F10");
  assert.ok(await page.locator("#menubar details[open]").count());
  await page.keyboard.press("F10");
  // Docked, it folds in the sidebar.
  assert.ok(await page.locator("#side").isVisible());
  await tool("dock").click();
  assert.equal(await page.locator("#extra-maps > section[data-view]").count(),1);
  assert.ok(await tool("move").isHidden() && await tool("size").isHidden());
  assert.equal(await page.evaluate(()=>document.activeElement.className),"view-dock");
  await tool("title").click();
  await canvas.waitFor({state:"hidden"});
  assert.equal(await tool("fold").getAttribute("aria-expanded"),"false");
  socket.write("move\r\n");
  await until(async()=> (await tool("title").textContent()).includes("Pier"));
  await tool("fold").click();
  await until(async()=> (await canvas.getAttribute("aria-label")).includes("Pier"));
  assert.doesNotMatch(await canvas.getAttribute("aria-label"),/Dunes|Map image/);
  // Docking opens a closed sidebar.
  await tool("dock").click();
  await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
  await page.locator("#side").waitFor({state:"hidden"});
  assert.ok(await panel.isVisible());
  await tool("dock").click();
  assert.ok(await page.locator("#side").isVisible() && await canvas.isVisible());
  await tool("dock").click();
  // Without its library, 3D says so and leaves the 2D map.
  await tool("solid").click();
  await until(async()=>await tool("note").textContent()==="3D view unavailable. Showing the 2D map.");
  assert.equal(await tool("solid").getAttribute("aria-pressed"),"false");
  assert.ok(await canvas.isVisible());
  socket.write("close\r\n");
  await panel.waitFor({state:"detached"});
  assert.equal(received,"");
  assert.deepEqual(errors,[]);
  console.log("Secondary map render, recenter, float, dock, collapse and close checks passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
