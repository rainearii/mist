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
    if (predicate()) return;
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
  const script = path.join(home, "init.lua");
  const pin = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgOPH/PwAFWgLHc/U9VAAAAABJRU5ErkJggg==", "base64");
  fs.writeFileSync(path.join(home, "pin.png"), pin);
  fs.writeFileSync(
    script,
    `
    echoLink("Scout", function() send("scout",false) end, "Look around")
    echo(" ")
    echoPopup("Supplies", {[[send("buy food",false)]], function() send("buy kit",false) end},
      {"Choose supplies", "<script>food</script>", "Kit"})
    echo("\\n")
    local area = addAreaName("Harbor")
    addRoom(1, area)
    addRoom(2, area)
    setRoomCoordinates(2, 1, 0, 0)
    setExit(1,2,"e")
    setRoomName(1,"Pier")
    setRoomName(2,"Docks")
    addRoom(3, area)
    setRoomCoordinates(3, 2, 0, 0)
    setRoomName(3,"Ferry")
    setExit(2,3,"n")
    tempExactMatchTrigger("At Docks", function() centerview(2) end)
    tempExactMatchTrigger("At Ferry", function() centerview(3) end)
    centerview(1)
    setBorderTop(56)
    createMapper(600,0,120,50)
    setCustomEnvColor(300,34,85,115)
    setRoomEnv(2,300)
    assert(addMapMenu("visits", nil, "Visits"))
    assert(addMapEvent("inspectRoom","roomQuery","visits","Inspect <room>"))
    registerAnonymousEventHandler("roomQuery",function(event,key,id)
        assert(key=="inspectRoom" and id==2 and getMapSelection().center==2)
        assert(getRoomWeight(id)==3)
        setRoomWeight(id,1)
        removeMapMenu("visits")
        clearMapSelection()
        send("inspected",false)
    end)
    assert(createMapLabel(area,"Port",-2,2,0,255,255,255,15,35,45,30,10,true,false,"Sans",255,255) >= 0)
    assert(createMapLabel(area,"Upstairs",0,1,1,255,255,255,15,35,45) >= 0)
    local pin=assert(createMapImageLabel(area,"pin.png",-2,-2,0,1,1,30,true))
    tempExactMatchTrigger("Remove pin",function() assert(deleteMapLabel(area,pin)) end)
    tempExactMatchTrigger("Selection check",function()
        local x,y,z=getMapMousePosition()
        local selected=getMapSelection()
        assert(selected.center==2 and #selected.rooms==1 and selected.rooms[1]==2)
        assert(math.abs(x-1)<0.1 and math.abs(y)<0.1 and z==0)
        assert(clearMapSelection())
        send("checked",false)
    end)
    setRoomChar(2,"X")
    setRoomCharColor(2,255,255,255)
    setMapBackgroundColor(12,34,56)
    setMapRoomExitsColor(98,130,190)
    tempExactMatchTrigger("Zoom map", function() setMapZoom(10,area) end)
    local action=Geyser.Label:new{name="inspect",x=10,y=10,width=120,height=36}
    action:setStyleSheet("background-color: #21404c; color: #ffffff; border-radius: 4px;")
    action:echo("<center><b>Inspect</b></center>")
    action:setClickCallback(function(event)
        assert(event.button=="LeftButton" and event.x>=0 and event.y>=0)
        send("inspect",false)
        action:hide()
    end)
    local probe=Geyser.Label:new{name="probe",x=310,y=10,width=90,height=36}
    probe:echo("Pointer")
    probe:setOnEnter(function(e)
        -- The first query answers for this event, before any motion report.
        local mx,my=getMousePosition()
        assert(mx==310+e.x and my==10+e.y, mx..","..my)
        if e.x>=0 and e.globalY then send("entered",false) end
    end)
    probe:setMoveCallback(function(e)
        if e.button=="NoButton" then send("moved",false) end
        at=e.globalX..","..e.globalY
        if e.buttons[1]=="LeftButton" then send("at "..at,false) end
        if e.buttons[1]=="LeftButton" and e.x < 0 and e.y > 36 then send("dragging",false) end
    end)
    probe:setWheelCallback(function(e) if e.angleDeltaY<0 then send("wheel",false) end end)
    probe:setDoubleClickCallback(function(e) if e.buttons[1]=="LeftButton" then send("doubled",false) end end)
    probe:setReleaseCallback(function(e)
        if e.button=="LeftButton" and #e.buttons==0 then send("released",false) end
        if at==e.globalX..","..e.globalY then send("kept end",false) end
        if e.x < 0 and e.y > 36 then send("dropped",false) end
    end)
    probe:setOnLeave(function() send("left widget",false) end)
    local chat=Geyser.MiniConsole:new{name="chat",x=150,y=10,width=150,height=36}
    chat:echo("Local channel ")
    echoLink("chat","Ping",function() send("chat ping",false) end,"Ping chat")
    local chatInput=Geyser.CommandLine:new{name="talk",x=410,y=10,width=150,height=36}
    chatInput:setPlaceholder("Talk")
    addCmdLineSuggestion("talk","harbour")
    addCmdLineSuggestion("haddock")
    addCmdLineSuggestion("harvest")
    addCmdLineBlacklist("HADDOCK")
    tempExactMatchTrigger("Edit command", function()
        setCmdLinePlaceholder("Orders")
        printCmdLine("go")
        appendCmdLine(" north")
        selectCmdLineText()
        printCmdLine("talk","ha")
        assert(setMainCommandLineGeometry(100,70,290,44))
    end)
    tempExactMatchTrigger("Reset command", function()
        resetMainCommandLineGeometry()
        resetCmdLinePlaceholder()
        clearCmdLine("talk")
    end)
    chatInput:setAction(function(text) send("say "..text,false) end)
    local safe=Geyser.Label:new{name="literal",x=310,y=10,width=80,height=36}
    safe:echo("<img src=x>")
    tempAlias("^l$",function() send("look",false) end)
  `,
  );
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  let socket,
    received = "",
    diagnostics = "";
  server.once("connection", (peer) => {
    socket = peer;
    peer.on("data", (chunk) => (received += chunk.toString("latin1")));
  });
  child = spawn(
    binary,
    ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
    { stdio: ["ignore", "ignore", "pipe"] },
  );
  child.stderr.on("data", (bytes) => (diagnostics += bytes.toString()));
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
  const url = diagnostics.match(/Console: (\S+)/)[1];
  socket.write(Buffer.from([255, 251, 201, 255, 253, 31, 255, 250, 201]));
  socket.write('Char.Vitals {"hp":42,"maxhp":"50"}');
  socket.write(Buffer.from([255, 240]));
  socket.write("\x1b]8;;https://game.example/map\x07Survey\x1b]8;;\x07\r\n");
  socket.write("\x1b[1;36mPier\x1b[0m\r\n<img src=x>\r\nReady> ");
  const page = await browser.newPage({ viewport: { width: 1080, height: 730 } });
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error));
  await page.goto(url);
  await page.waitForSelector("#status.live");
  await page.waitForFunction(() => document.querySelector("#log").innerText.includes("Ready>"));
  assert.equal(new URL(page.url()).hash, "");
  const hint = page.locator('#log button[title="https://game.example/map"]');
  assert.equal(await hint.innerText(), "Survey");
  await hint.click();
  assert.equal(await page.locator("#url-origin").textContent(),"https://game.example");
  assert.equal(await page.locator("#game-url button:focus").innerText(),"Cancel");
  await page.keyboard.press("Escape");
  assert.equal(await page.locator("#log a").count(), 0);
  const scout = page.locator("#log button").filter({ hasText: "Scout" });
  const supplies = page.locator("#log button").filter({ hasText: "Supplies" });
  const popup = page.locator("#link-menu");
  assert.equal(await scout.getAttribute("title"), "Look around");
  await scout.click();
  await until(() => received.includes("scout\r\n"));
  await supplies.press("Enter");
  await popup.waitFor();
  assert.equal(await popup.locator("script").count(), 0);
  assert.equal(await popup.locator("button").first().textContent(), "<script>food</script>");
  await page.keyboard.press("Escape");
  assert.ok(await supplies.evaluate((el) => el === document.activeElement));
  await supplies.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await until(() => received.includes("buy kit\r\n"));
  assert.ok(!received.includes("buy food"));
  await supplies.click();
  await popup.locator("button").first().click();
  await until(() => received.includes("buy food\r\n"));
  assert.equal(await page.locator("#log img").count(), 0);
  assert.match(await page.locator("#log").innerText(), /<img src=x>/);
  assert.match(await page.locator("#vitals").innerText(), /42 \/ 50/);
  assert.equal(await page.locator("#room").innerText(), "Pier");
  assert.ok(await page.locator("#embedded-map").isVisible());
  assert.equal(await page.locator("#side").isVisible(), false);
  await page.locator(':is(#toggle,#toolbar [data-for="show-map"]):visible').click();
  assert.ok(await page.locator("#side").isVisible());
  assert.ok(await page.locator("#map").isHidden());
  assert.ok(await page.locator("#zoom").isHidden());
  assert.ok(await page.locator("#vitals").isVisible());
  await page.click("#second-map");
  assert.ok(await page.locator("#map").isVisible());
  const pixels = (id) => page.locator(id).evaluate((canvas) => canvas.toDataURL());
  assert.equal(await page.locator("#floor").innerText(), "Z 0");
  assert.equal(await page.locator("#area").innerText(), "Harbor");
  for (const canvas of ["#map", "#embedded-map"]) {
    assert.match(await page.locator(canvas).getAttribute("aria-label"), /Floor 0.*Pier #1.*X Docks #2/);
    assert.match(await page.locator(canvas).getAttribute("aria-label"), /Port/);
    assert.doesNotMatch(await page.locator(canvas).getAttribute("aria-label"), /Upstairs/);
    const bg = await page.locator(canvas).evaluate(c => [...c.getContext("2d").getImageData(1,1,1,1).data]);
    assert.deepEqual(bg, [12,34,56,255]);
  }
  // The label background is unique in this map. Check actual rendering too.
  assert.ok(await page.locator("#map").evaluate(canvas => {
    const data = canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height).data;
    for (let i = 0; i < data.length; i += 4) {
      if (data[i] === 15 && data[i+1] === 35 && data[i+2] === 45 && data[i+3] === 255) return true;
    }
    return false;
  }));
  await page.waitForFunction(() => ["#map","#embedded-map"].every(selector => {
    const canvas = document.querySelector(selector);
    const data = canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height).data;
    for (let i=0; i<data.length; i+=4) {
      if (data[i]===0 && data[i+1]===200 && data[i+2]===255 && data[i+3]===255) return true;
    }
    return false;
  }));
  const original = await pixels("#map");
  const embedded = await pixels("#embedded-map");
  assert.ok(await page.locator("#zoom-out").isDisabled());
  await page.locator("#zoom-in").click();
  assert.equal(await page.locator("#zoom-reset").innerText(), "125%");
  assert.notEqual(await pixels("#map"), original);
  assert.equal(await pixels("#embedded-map"), embedded);
  await page.locator("#zoom-out").click();
  assert.equal(await pixels("#map"), original);
  for (let i = 0; i < 6; i++) await page.locator("#zoom-in").click();
  assert.ok(await page.locator("#zoom-in").isDisabled());
  const map = page.locator("#map");
  const east = (zoom) =>
    map.evaluate(
      (canvas, scale) => ({
        x: canvas.clientWidth / 2 + (Math.min(canvas.clientWidth, canvas.clientHeight) * scale) / 10,
        y: canvas.clientHeight / 2,
      }),
      zoom,
    );
  const position = await east(2.5);
  const centre = await east(0);
  const focused = await pixels("#map");
  const box = await map.boundingBox();
  // Drag Docks into the centre. The click synthesized on release must not move.
  await page.mouse.move(box.x + position.x, box.y + position.y);
  await page.mouse.down();
  await page.mouse.move(box.x + centre.x, box.y + centre.y, {steps:5});
  await page.mouse.up();
  await page.locator("#map-recenter").waitFor();
  assert.notEqual(await pixels("#map"), focused);
  assert.equal(await pixels("#embedded-map"), embedded);
  await map.click({position:centre,modifiers:["Shift"]});
  await page.locator("#map-clear").waitFor();
  assert.deepEqual(await page.evaluate(() => current.map.selected), [2]);
  await page.locator("#map-clear").click();
  await page.locator("#map-clear").waitFor({state:"hidden"});
  await page.locator("#map-recenter").click();
  assert.equal(await pixels("#map"), focused);
  assert.ok(!received.includes("e\r\n"));
  await map.hover({ position });
  assert.equal(await map.getAttribute("title"), "Docks · Move e");
  assert.equal(await page.locator("#map-detail").innerText(), "X Docks #2 · Env 300");
  assert.equal(await page.locator("#map-chip").evaluate(node => node.style.backgroundColor), "rgb(34, 85, 115)");
  await map.click({position,button:"right"});
  const tools = page.locator("#room-tools");
  assert.equal(await tools.locator("[name=name]").inputValue(),"Docks");
  await tools.locator("[name=weight]").fill("3");
  await tools.getByText("Apply changes").click();
  await page.waitForFunction(() => current.map.rooms.find(r => r.id===2)?.edit.weight===3);
  await map.click({position,button:"right"});
  await tools.getByText("Directional exits").click();
  const dir = tools.locator("#exit-direction");
  const dest = tools.locator("#exit-destination");
  const reverse = tools.locator("#exit-reverse");
  await dir.selectOption({label:"Up · None"});
  await dest.selectOption("1");
  await reverse.check();
  await tools.locator("#exit-apply").click();
  await page.waitForFunction(() => current.map.rooms.find(r => r.id===2)?.up &&
    current.map.rooms.find(r => r.id===1)?.down);
  for (const [id, label, prop] of [[2,"Up · #1","up"],[1,"Down · #2","down"]]) {
    await map.click({position,button:"right"});
    await tools.locator("#tool-room").selectOption(String(id));
    await tools.getByText("Directional exits").click();
    await dir.selectOption({label});
    await dest.selectOption("-1");
    assert.ok(await reverse.isDisabled());
    await tools.locator("#exit-apply").click();
    await page.waitForFunction(([id,key]) => current.map.rooms.find(r => r.id===id)?.[key]===false,[id,prop]);
  }
  await map.click({position,button:"right"});
  await tools.getByText("Save map copy").click();
  await tools.locator("#copy-name").fill("Harbour");
  await tools.locator("#copy-format").selectOption("json");
  await tools.locator("#copy-save").click();
  await tools.getByText("Saved map/map-Harbour.json in this profile.").waitFor();
  assert.ok(fs.readFileSync(path.join(home,"map","map-Harbour.json"),"utf8").includes("Docks"));
  await tools.locator("#copy-save").click();
  await tools.getByText("Name in use. Choose a new name.").waitFor();
  await tools.getByText("Save map copy").click();
  await tools.getByText("Visits").click();
  await tools.getByText("Inspect <room>").click();
  await until(() => received.includes("inspected\r\n"));
  await page.waitForFunction(() => !current.map.tools.length);
  const clear = page.locator("#map-clear");
  await map.click({ position, modifiers: ["Shift"] });
  await clear.waitFor();
  assert.equal(await clear.innerText(),"Clear 1");
  socket.write("\r\nSelection check\r\n");
  await until(() => received.includes("checked\r\n"));
  await clear.waitFor({state:"hidden"});
  const select = page.locator("#map-select");
  await select.click();
  await map.click({ position });
  await clear.waitFor();
  await clear.click();
  await clear.waitFor({state:"hidden"});
  await select.click();
  assert.ok(!received.includes("e\r\n"));
  await map.click({ position });
  await until(() => received.includes("e\r\n"));
  await page.locator("#zoom-reset").click();
  assert.equal(await pixels("#map"), original);
  const headers = { Authorization: "Bearer " + new URL(url).hash.slice(1) };
  const state = await (await fetch(new URL("/state", url), { headers })).json();
  const image = state.map.labels.find(label => label.image);
  assert.ok(image);
  const resource = new URL("/map-image?id=" + image.image, url);
  assert.equal((await fetch(resource)).status, 401);
  // One map unit at zoom 30: kept as a 30 by 30 picture in the pin's colour, not as the file.
  const drawn = Buffer.from(await (await fetch(resource, { headers })).arrayBuffer());
  const texture = png => page.evaluate(async bytes => {
    const image = await createImageBitmap(new Blob([Uint8Array.from(bytes)], { type: "image/png" }));
    const context = new OffscreenCanvas(image.width, image.height).getContext("2d");
    context.drawImage(image, 0, 0);
    const { data } = context.getImageData(0, 0, image.width, image.height);
    const colours = new Set();
    for (let i = 0; i < data.length; i += 4) colours.add(data.slice(i, i + 4).join());
    return { width: image.width, height: image.height, colours: [...colours] };
  }, [...png]);
  const source = await texture(pin);
  assert.deepEqual(await texture(drawn), { width: 30, height: 30, colours: source.colours });
  socket.write("Remove pin\r\n");
  await page.waitForFunction(() => !document.querySelector("#map").getAttribute("aria-label").includes("Map image"));
  assert.equal((await fetch(resource, { headers })).status, 404);
  const withoutPin = await pixels("#map");
  assert.notEqual(withoutPin, original);
  const action = page.locator("#widgets [data-name=inspect]");
  await action.waitFor();
  assert.equal(await action.locator("b").innerText(), "Inspect");
  assert.equal(await page.locator("#widgets img").count(), 0);
  assert.match(await page.locator("#widgets [data-name=chat]").innerText(), /Local channel/);
  const probe = page.locator("#widgets [data-name=probe]");
  await probe.hover();
  await until(() => received.includes("entered\r\n") && received.includes("moved\r\n"));
  await page.mouse.wheel(0, 120);
  await until(() => received.includes("wheel\r\n"));
  await probe.dblclick();
  await until(() => received.includes("doubled\r\n") && received.includes("released\r\n"));
  const bounds = await probe.boundingBox();
  await page.mouse.down();
  await page.mouse.move(bounds.x - 40, bounds.y + 75);
  await until(() => received.includes("dragging\r\n"));
  await page.mouse.up();
  await until(() => received.includes("dropped\r\n"));
  assert.equal(received.match(/dropped\r\n/g)?.length, 1);
  // Fast motion is thinned out, but scripts always see where it ended:
  // before the button is released, and when the pointer rests.
  const sweep = async (release) => {
    const start = received.length;
    await probe.evaluate((node, release) => {
      const box = node.getBoundingClientRect();
      const fire = (type, i, buttons) => node.dispatchEvent(new MouseEvent(type, {
        bubbles: true, button: 0, buttons, detail: 1,
        clientX: box.x + 10 + i, clientY: box.y + 10, screenX: 300 + i, screenY: 200,
      }));
      fire("mousedown", 0, 1);
      for (let i = 1; i <= 60; i++) fire("mousemove", i, 1);
      if (release) fire("mouseup", 60, 0);
      else window.endSweep = () => fire("mouseup", 60, 0);
    }, release);
    return () => received.slice(start);
  };
  let swept = await sweep(true);
  await until(() => swept().includes("released\r\n"));
  await until(() => swept().includes("kept end\r\n"));
  assert.ok(swept().match(/^at /gm).length < 10, "Fast motion is thinned out");
  swept = await sweep(false);
  await until(() => swept().includes("at 360,200\r\n"));
  await page.evaluate(() => window.endSweep());
  await until(() => swept().includes("released\r\n"));
  await action.hover();
  await until(() => received.includes("left widget\r\n"));
  await action.click();
  await until(() => received.includes("inspect\r\n"));
  await action.waitFor({ state: "detached" });
  await page.locator("#widgets [data-name=chat] button").click();
  await until(() => received.includes("chat ping\r\n"));
  const talk = page.locator("#widgets [data-name=talk] input");
  await talk.fill("hello");
  await talk.press("Enter");
  await until(() => received.includes("say hello\r\n"));
  const field = page.locator("#line");
  socket.write("\r\nEdit command\r\n");
  await page.waitForSelector("#surface #entry");
  assert.ok(await field.evaluate(i=>i.clientWidth>130),"Package command line has room for text");
  assert.ok(await page.isVisible("#console > #detached-controls #find-input"));
  assert.equal(await field.getAttribute("placeholder"), "Orders");
  assert.equal(await field.inputValue(), "go north");
  assert.deepEqual(await field.evaluate(i => [i.selectionStart,i.selectionEnd]), [0,8]);
  await talk.press("Tab");
  assert.equal(await talk.inputValue(), "harbour");
  await field.fill("take ha");
  await field.press("Tab");
  assert.equal(await field.inputValue(), "take harvest");
  await field.press("Shift+Tab");
  assert.equal(await field.inputValue(), "take ha");
  await field.press("Escape");
  await field.press("Tab");
  assert.ok(await field.evaluate(i => document.activeElement !== i));
  await field.fill("inspect oce");
  socket.write("Oceanfront\r\nReset command\r\n");
  await page.waitForSelector("#console > #entry");
  assert.ok(await page.isVisible("#entry #find-input"));
  assert.equal(await field.inputValue(), "inspect oce");
  assert.equal(await talk.inputValue(), "");
  await field.press("Tab");
  assert.equal(await field.inputValue(), "inspect Oceanfront");
  await field.fill("l");
  await field.press("Enter");
  await until(() => received.includes("look\r\n") && received.includes("\xff\xfa\x1f"));
  await supplies.click();
  await popup.waitFor();
  socket.write(Buffer.from([255, 251, 1]));
  await page.waitForSelector("#line[type=password]");
  assert.ok(await talk.isDisabled());
  assert.equal(await scout.count(), 0);
  assert.ok(await popup.isHidden());
  assert.ok(await page.locator("#room-query").isDisabled());
  await map.click({ position: await east(1) });
  assert.equal(await map.getAttribute("title"), "Docks");
  await field.fill("hidden_test");
  await field.press("Enter");
  await until(() => received.includes("hidden_test\r\n"));
  assert.equal(received.match(/e\r\n/g)?.length, 1);
  socket.write(Buffer.from([255, 252, 1]));
  await page.waitForSelector("#line[type=text]");
  assert.ok(await scout.isEnabled());
  await field.press("ArrowUp");
  assert.equal(await field.inputValue(), "l");
  assert.doesNotMatch(await page.locator("#log").innerText(), /hidden_test/);
  const destination = page.locator("#destination");
  const walk = page.locator("#walk");
  const cancel = page.locator("#cancel-walk");
  await page.press("#line", "Alt+p");
  await page.click("#pref-map");
  await page.check("[name=routePreview]");
  await page.click("#display-save");
  await page.waitForSelector("#display", { state: "hidden" });
  // A confirmed setting is in the very next state, or a quick click uses the old one.
  const late = await page.evaluate(async () => {
    for (let turn = 0; turn < 10; turn++) {
      const start = await (await fetch("/state", { headers: auth })).json();
      const wanted = !start.display.interface.routePreview;
      const after = { ...start.display, interface: { ...start.display.interface, routePreview: wanted } };
      const saved = await fetch("/display", {
        method: "POST",
        headers: { ...auth, "Content-Type": "application/json" },
        body: JSON.stringify({ profile: start.profileGeneration, before: start.display, after, persist: false }),
      });
      if (!saved.ok) throw Error("display " + saved.status);
      const next = await (await fetch("/state", { headers: auth })).json();
      if (next.display.interface.routePreview !== wanted) return true;
    }
    return false;
  });
  assert.equal(late, false, "a display setting was confirmed before it was in effect");
  await page.waitForFunction(() => current.display.interface.routePreview);
  await map.press("ArrowRight");
  await map.click({ position: await east(1) });
  await walk.waitFor();
  assert.match(await page.locator("#route-status").innerText(), /Ferry #3/);
  assert.equal(await page.locator("#directions").innerText(), "e → n");
  assert.notEqual(await pixels("#map"), withoutPin);
  assert.equal(received.match(/e\r\n/g)?.length, 1);
  await cancel.click();
  await cancel.waitFor({ state: "hidden" });
  await map.press("Home");
  assert.equal(await pixels("#map"), withoutPin);

  const query = page.locator("#room-query");
  const results = page.locator("#search-results button");
  await query.fill("hArBoR");
  await query.press("Enter");
  await results.nth(2).waitFor();
  assert.ok(await results.filter({ hasText: "Pier" }).isDisabled());
  await results.filter({ hasText: "Ferry" }).click();
  await walk.waitFor();
  assert.ok(await query.isDisabled());
  assert.equal(await destination.inputValue(), "3");
  await cancel.click();
  await query.waitFor();
  await query.fill("<img src=x>");
  await query.press("Enter");
  await page.waitForFunction(() =>
    document.querySelector("#search-summary").textContent.includes("<img src=x>"),
  );
  assert.equal(await page.locator("#search-summary img").count(), 0);
  await query.fill("");
  await query.press("Enter");
  await page.waitForFunction(() => !document.querySelector("#search-summary").textContent);
  await destination.fill("3");
  await destination.press("Enter");
  await walk.click();
  await until(() => received.match(/e\r\n/g)?.length === 2);
  await page.waitForSelector('#route-info[data-status="walking"]');
  assert.ok(!received.includes("n\r\n"));
  socket.write("\r\nAt Docks\r\n");
  await until(() => received.includes("n\r\n"));
  socket.write("At Ferry\r\n");
  await page.waitForSelector('#route-info[data-status="arrived"]');
  assert.equal(await page.locator("#room").innerText(), "Ferry");
  await cancel.click();
  socket.write("Zoom map\r\n");
  await page.waitForFunction(() => document.querySelector("#zoom-reset").textContent === "200%");
  await page.setViewportSize({ width: 375, height: 660 });
  await page.locator(':is(#toggle,#toolbar [data-for="show-map"]):visible').click();
  assert.equal(await page.locator("#side").isVisible(), false);
  page.on("dialog", (dialog) => dialog.accept());
  await page.click("#games-menu summary");
  await page.locator("#quit").click();
  await until(() => child.exitCode !== null);
  assert.equal(child.exitCode, 0);
  assert.deepEqual(errors, []);
  console.log("Console browser checks passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home, { recursive: true });
}
