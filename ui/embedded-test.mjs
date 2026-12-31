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
  const script = path.join(home, "embedded.lua");
  fs.writeFileSync(script,`
    local area=addAreaName("Coast")
    addRoom(1,area); setRoomName(1,"Pier"); centerview(1)
    addRoom(2,area); setRoomCoordinates(2,3,0,0)
    setExit(1,2,"e"); setExit(2,1,"w")
    setBorderTop(180)
    local px,py = getMousePosition()
    createLabel("tracker", px, py, 6, 6, true)
    local function follow()
      local mx,my = getMousePosition()
      moveWindow("tracker", mx, my)
      if mx ~= 466 or my ~= 62 then tempTimer(0.03,follow) end
    end
    follow()
    createMapper(600,0,190,180)
    tempExactMatchTrigger("transparent map",function() setMapBackgroundColor(9,14,18,24) end)
    createLabel("statsTable",410,90,118,60,true)
    echo("statsTable",[[<table width="100%" cellpadding="2" style="font-size:8pt"><tr><td>Spendable XP</td><td align="right"><b>2,347,631</b></td></tr></table>]])
    createLabel("chatOverlay",600,0,190,180,true)
    setLabelClickCallback("chatOverlay",function() raiseWindow("mapper") end)
    tempExactMatchTrigger("lower map",function() lowerWindow("mapper") end)
    tempExactMatchTrigger("close chat",function() hideWindow("chatOverlay") end)
    local deck = Adjustable.TabWindow:new{
      name="deck", x=0,y=0,width=400,height=180,tabBarHeight=32,
      tabs={"Crew","Cargo"},current="Crew"
    }
    deck.Crewcenter:echo("Crew roster")
    deck.Cargocenter:echo("Cargo manifest")
    local notes = Geyser.CommandLine:new({name="cargoNotes",x=5,y=55,width="50%",height=24},deck.Cargocenter)
    tempExactMatchTrigger("float notes",function() assert(deck:detachTab("Cargo",10,210)) end)
    tempExactMatchTrigger("dock notes",function() assert(deck:attachTab("Cargo")) end)
    setRoomName(2,"Market")
    addRoom(3,area); setRoomName(3,"Hill"); setRoomCoordinates(3,3,1,0)
    setExit(2,3,"n")
    for id,name in ipairs({"pier","market","hill"}) do
      tempExactMatchTrigger("at "..name,function() centerview(id) end)
    end
    tempAlias("^e$",function() send("go east",false) end)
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
  const page=await browser.newPage({deviceScaleFactor:2,viewport:{width:1180,height:760}});
  const errors=[];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.locator("#embedded-map").waitFor();
  const mapStyle = () => page.locator("#embedded-map").evaluate(canvas => {
    const css = getComputedStyle(canvas);
    return [css.backgroundImage, css.backgroundColor, canvas.getContext("2d").getImageData(0,0,1,1).data[3]];
  });
  assert.match((await mapStyle())[0], /radial-gradient/);
  socket.write("transparent map\r\n");
  await until(async () => (await mapStyle())[2] === 24);
  assert.deepEqual(await mapStyle(), ["none", "rgba(0, 0, 0, 0)", 24]);
  assert.equal(await page.locator('[data-name="statsTable"] b').evaluate(b => {
    const bounds = b.closest(".label").getBoundingClientRect();
    return b.getClientRects().length === 1 && b.getBoundingClientRect().right <= bounds.right;
  }), true);
  // Qt lays table rows out at the font's own line height; packages place dividers by it.
  const rows = await page.locator('[data-name="statsTable"] tr').evaluate(row => {
    const probe = document.createElement("div");
    const table = getComputedStyle(row.closest("table"));
    probe.textContent = "Spendable XP";
    probe.style.cssText = "position:absolute;white-space:nowrap";
    probe.style.font = table.fontStyle + " " + table.fontWeight + " " + table.fontSize + "/normal " + table.fontFamily;
    row.closest("table").parentElement.append(probe);
    row.style.whiteSpace = "nowrap";
    const sizes = [row.getBoundingClientRect().height, probe.getBoundingClientRect().height + 4];
    row.style.whiteSpace = "";
    probe.remove();
    return sizes;
  });
  assert.ok(Math.abs(rows[0]-rows[1]) < 0.6, `row ${rows[0]}px, expected ${rows[1]}px`);
  const topLayer = async () => page.locator("#embedded-map").evaluate(canvas => {
    const box = canvas.getBoundingClientRect();
    const target = document.elementFromPoint(box.x+40,box.y+40);
    return target.closest("[data-name]")?.dataset.name ?? target.id;
  });
  assert.equal(await topLayer(),"chatOverlay");
  await page.locator('[data-name="chatOverlay"]').click();
  await until(async () => await topLayer() === "embedded-map");
  socket.write("lower map\r\n");
  await until(async () => await topLayer() === "chatOverlay");
  socket.write("close chat\r\n");
  await until(async () => await topLayer() === "embedded-map");
  assert.ok(!received.includes("go east"));
  const surface = await page.locator("#surface").boundingBox();
  await page.mouse.move(surface.x + 466.5, surface.y + 62.5);
  await until(async () => {
    const tracker = await page.locator('[data-name="tracker"]').boundingBox();
    return tracker && tracker.x === surface.x + 466 && tracker.y === surface.y + 62;
  });
  const tab = name => page.locator(`[data-name="deck.tab.${name}"]`);
  const crew = tab("Crew.page");
  const cargo = tab("Cargo.page");
  await crew.waitFor();
  assert.ok(!await cargo.isVisible());
  await tab("Cargo").click();
  await cargo.waitFor();
  assert.match(await cargo.innerText(), /Cargo manifest/);
  assert.ok(!await crew.isVisible());
  await tab("Crew").click();
  await crew.waitFor();
  assert.ok(!await cargo.isVisible());
  const crewBounds = await tab("Crew").boundingBox();
  const cargoBounds = await tab("Cargo").boundingBox();
  await page.mouse.move(crewBounds.x + 20, crewBounds.y + 12);
  await page.mouse.down();
  await page.mouse.move(cargoBounds.x + 20, cargoBounds.y + 12, {steps:5});
  await page.mouse.up();
  await until(async () => (await tab("Crew").boundingBox()).x === cargoBounds.x);
  assert.equal((await tab("Cargo").boundingBox()).x, crewBounds.x);
  assert.ok(await crew.isVisible());
  await tab("Cargo").click();
  await cargo.waitFor();
  assert.match(await cargo.innerText(), /Cargo manifest/);
  const detachCargo = async () => {
    const b = await tab("Cargo").boundingBox();
    await page.mouse.move(b.x+30,b.y+12);
    await page.mouse.down();
    await page.mouse.move(b.x+30,b.y+245,{steps:5});
    await page.mouse.up();
    await tab("Cargo.floatexitLabel").waitFor();
    assert.ok(await crew.isVisible());
    assert.ok((await cargo.boundingBox()).y > b.y+180);
    assert.match(await cargo.innerText(), /Cargo manifest/);
  };
  await detachCargo();
  await tab("Cargo.floatexitLabel").click();
  await tab("Cargo.floatexitLabel").waitFor({state:"detached"});
  assert.ok(!await crew.isVisible());
  assert.equal((await cargo.boundingBox()).y,crewBounds.y+32);
  await detachCargo();
  await tab("Cargo").click();
  await tab("Cargo.floatexitLabel").waitFor({state:"detached"});
  assert.match(await cargo.innerText(), /Cargo manifest/);
  const notes = page.locator('[data-name="cargoNotes"] input');
  await notes.fill("unsent draft");
  await notes.evaluate(n=>n.setSelectionRange(2,7,"backward"));
  for (const command of ["float notes","dock notes"]) {
    socket.write(command+"\r\n");
    await tab("Cargo.floatexitLabel").waitFor({state:command==="float notes"?"visible":"detached"});
    assert.deepEqual(await notes.evaluate(n=>[n.value,document.activeElement===n,n.selectionStart,n.selectionEnd,n.selectionDirection]),
      ["unsent draft",true,2,7,"backward"]);
  }
  await page.locator("#line").focus();
  const map = page.locator("#embedded-map");
  const side = page.locator("#side");
  const pixels = () => map.evaluate(c => c.toDataURL());
  const original = await pixels();
  const box = await map.boundingBox();
  const {x,y} = {x:box.x + box.width / 2, y:box.y + box.height / 2};
  const step = Math.min(box.width, box.height) / 10;
  assert.ok(!await side.isVisible());
  await page.mouse.move(x,y);
  await page.mouse.down();
  await page.mouse.move(x-step,y,{steps:4});
  await page.mouse.up();
  assert.notEqual(await pixels(),original);
  await page.mouse.wheel(0,-100);
  await until(async () => {
    await page.mouse.move(x+step*2.5,y);
    return /Market.*Move e/.test(await map.getAttribute("title"));
  });
  await page.mouse.click(x+step*2.5,y);
  await until(() => received.includes("go east\r\n"));
  await map.press("Home");
  assert.equal(await pixels(),original);
  await map.click({position:{x:box.width/2+3*step,y:box.height/2},modifiers:["Shift"]});
  await page.waitForFunction(()=>current.map.selected.includes(2));
  await map.click({position:{x:box.width/2+3*step,y:box.height/2},button:"right"});
  await page.locator("#room-tools").waitFor();
  await page.click("#close-room-tools");
  const hill = {position:{x:box.width/2+3*step,y:box.height/2-step}};
  const moves = () => received.match(/go east\r\n/g)?.length;
  const at = async id => {
    socket.write(`at ${["","pier","market","hill"][id]}\r\n`);
    await page.waitForFunction(id=>current.map.rooms.some(r=>r.current && r.id===id),id);
  };
  // A distant room is walked to at once, and the closed sidebar stays closed.
  await map.click(hill);
  await until(() => moves() === 2);
  assert.match(await map.getAttribute("title"),/Hill.*Walk here/);
  assert.ok(!await side.isVisible());
  await at(2);
  await until(() => received.includes("\nn\r\n"));
  await at(3);
  await page.waitForFunction(()=>current.walk.status==="arrived");
  assert.ok(!await side.isVisible());
  assert.equal(await page.locator("#notice").innerText(),"");
  // A failed walk says so although the sidebar is closed.
  await at(1);
  await map.click(hill);
  await until(() => moves() === 3);
  await at(3);
  await page.waitForFunction(()=>document.querySelector("#notice").textContent.includes("Unexpected room"));
  assert.ok(!await side.isVisible());
  await at(1);
  await page.press("#line","Alt+p");
  await page.click("#pref-map");
  assert.ok(!await page.isChecked("[name=routePreview]"));
  await page.check("[name=routePreview]");
  await page.click("#display-save");
  await page.waitForSelector("#display",{state:"hidden"});
  assert.ok(JSON.parse(fs.readFileSync(path.join(home,"display.json"))).interface.routePreview);
  await map.click(hill);
  await page.locator("#walk").waitFor();
  assert.equal(moves(),3);
  assert.ok(await side.isVisible());
  assert.match(await page.locator("#route-status").innerText(), /Hill #3/);
  assert.ok(await page.locator("#map").isHidden());
  await page.click("#cancel-walk");
  assert.ok(await page.locator("#focus-log").isHidden(), "only in the Window menu while the toolbar shows");
  await page.click("#window-menu summary");
  await page.click("#menu-console");
  assert.ok(await map.isHidden());
  assert.ok(await page.locator("#map").isVisible());
  // The way back is in sight. It goes once used, and typing goes on.
  await page.locator("#focus-log").press("Enter");
  assert.ok(await page.locator("#focus-log").isHidden());
  assert.equal(await page.evaluate(()=>document.activeElement.id),"line");
  assert.ok(await map.isVisible());
  assert.ok(await page.locator("#map").isHidden());
  await page.click("#window-menu summary");
  await page.click("#hide-package-map");
  assert.ok(await map.isHidden());
  assert.ok(await page.isVisible("#map"));
  assert.ok(await page.isVisible('[data-name="tracker"]'));
  await page.click("#window-menu summary");
  await page.click("#hide-package-map");
  assert.ok(await map.isVisible());
  assert.ok(await page.isHidden("#map"));
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#line[type=password]");
  await map.click({position:{x:box.width/2+3*step,y:box.height/2}});
  assert.equal(await map.getAttribute("title"),"Market");
  await pause(150);
  assert.equal(moves(),3);
  for (const width of [360,400,480]) {
    await page.locator(':is(#toggle,#toolbar [data-for="show-map"]):visible').waitFor();
    await page.setViewportSize({width,height:560});
    assert.ok(await page.locator("#menubar").evaluate(bar=>bar.scrollWidth<=innerWidth));
    await page.click("#window-menu summary");
    await page.click("#menu-console");
    assert.ok(await map.isHidden());
    await page.click("#window-menu summary");
    await page.click("#menu-console");
    assert.ok(await map.isVisible());
  }
  assert.deepEqual(errors,[]);
  console.log("Pointer tracking, Geyser tab switching, embedded map pan, zoom, movement, selection, editing, route and hidden input passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
