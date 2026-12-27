import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";

const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-inspect-"));
let socket, child, diagnostic="";
const server = net.createServer(s=>{socket=s;s.on("error",()=>{});s.resume()});
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const binary=process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
  const script=path.join(home,"mapped.lua");
  fs.writeFileSync(script,'addRoom(14); centerview(14); assert(setConfig("show3dMapView",true))');
  child=spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home,"--script",script],
    {stdio:["ignore","ignore","pipe"],env:{...process.env,MUD_DESKTOP_TAB:"1",MUD_DESKTOP_RESIZE_KEY:"a".repeat(64)}});
  child.stderr.on("data",chunk=>diagnostic+=chunk);
  for(let i=0;i<400&&(!socket||!diagnostic.includes("Console: "));i++) await pause(50);
  const page=await browser.newPage({viewport:{width:1050,height:750}});
  page.setDefaultTimeout(7000);
  await page.goto(diagnostic.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  const review=async()=>{
    await page.click("#log-menu summary");
    await page.click("#review-output");
    await page.waitForSelector("#console-review:visible");
  };
  socket.write("Review first line\r\nReview second line\r\n");
  await page.waitForFunction(()=>current.lines.some(row=>row.some(span=>span.text.includes("Review second"))));
  await review();
  const reading=page.locator("#console-review [role=status]");
  await page.keyboard.press("ArrowUp");
  assert.match(await reading.innerText(),/Review first/);
  socket.write("Review third line\r\n");
  await page.waitForFunction(()=>current.lines.some(row=>row.some(span=>span.text.includes("Review third"))));
  assert.match(await reading.innerText(),/Review first/);
  await page.keyboard.press("End");
  assert.match(await reading.innerText(),/Review third/);
  await page.keyboard.press("Control+f");
  const query=page.locator("#review-search input");
  await query.fill("Review first");
  await query.press("Enter");
  assert.match(await reading.innerText(),/Review first/);
  await query.press("Escape");
  assert.ok(await query.isHidden());
  assert.equal(await query.inputValue(),"");
  await page.keyboard.press("Escape");
  await page.waitForSelector("#line:focus");
  const inspect=async()=>{
    await page.click("#log-menu summary");
    await page.click("#room-inspect");
  };
  await inspect();
  const filter=page.locator("#room-filter");
  const compare=page.locator("#room-compare");
  const fields=page.locator("#room-fields");
  await fields.getByText(/Waiting for room/).waitFor();
  const room=msg=>socket.write(Buffer.concat([Buffer.from([255,250,201]),Buffer.from(msg),Buffer.from([255,240])]));
  socket.write(Buffer.from([255,251,201]));
  room('room {"id":12,"name":"<b>Harbour</b>","exit_ids":{"east":13},"auth":"private-marker"}');
  await fields.getByText("room.exit_ids.east").waitFor();
  assert.equal(await fields.locator("b").count(),0);
  assert.match(await fields.innerText(),/<b>Harbour/);
  assert.doesNotMatch(await fields.innerText(),/private-marker/);
  await filter.fill("ROOM ID");
  assert.equal(await fields.locator("tbody tr").count(),1);
  await fields.getByText("room.id",{exact:true}).waitFor();
  await page.click("#room-freeze");
  await filter.fill("exit_ids");
  await fields.getByText("room.exit_ids.east").waitFor();
  await filter.fill("");
  await compare.click();
  await fields.getByText(/No changes/).waitFor();
  room('room {"id":14,"area":"Beach","exit_ids":{"east":13},"token":"private-marker"}');
  await fields.getByText("Beach").waitFor();
  assert.deepEqual(await fields.locator("tbody tr").evaluateAll(rows=>rows.map(r=>Array.from(r.cells,c=>c.textContent)).sort()),[
    ["Added","Area","—","Beach","room.area"],
    ["Changed","Room ID","12","14","room.id"],
    ["Removed","Name","<b>Harbour</b>","—","room.name"]
  ]);
  assert.equal(await fields.locator("b").count(),0);
  await filter.fill("harBOUR");
  assert.equal(await fields.locator("tbody tr").count(),1);
  await filter.fill("private-marker");
  await fields.getByText(/No fields match/).waitFor();
  await filter.fill("");
  room('room {"id":15,"name":"<b>Harbour</b>","exit_ids":{"east":13}}');
  await fields.getByText("15",{exact:true}).waitFor();
  assert.equal(await fields.locator("tbody tr").count(),1);
  await fields.getByText("12",{exact:true}).waitFor();
  await compare.click();
  await fields.getByText("room.exit_ids.east").waitFor();
  assert.doesNotMatch(await fields.innerText(),/Beach/);
  room('Room.Info {"num":13,"area":"Island","exits":{"w":{"id":12}}}');
  socket.write("Moved to Island\r\n");
  await page.waitForFunction(()=>document.getElementById("log").textContent.includes("Moved to Island"));
  assert.doesNotMatch(await fields.innerText(),/Island/);
  await page.click("#room-freeze");
  await fields.getByText("Room.Info.exits.w.id").waitFor();
  assert.doesNotMatch(await fields.innerText(),/Harbour/);
  // Preview one property from two recognized paths. The chosen path
  // must not fall back to the other one when it disappears.
  room('Room.Info {"num":13,"id":51,"area":"Island","auth":"private-marker"}');
  await fields.getByText("Room.Info.id",{exact:true}).waitFor();
  const preview=page.locator("#room-preview");
  await preview.click();
  const source=fields.getByLabel("Room ID source");
  const projected=source.locator("xpath=ancestor::tr");
  assert.equal(await projected.locator("td").nth(1).textContent(),"—");
  assert.doesNotMatch(await fields.textContent(),/private-marker/);
  const issues=page.locator("#room-source-issues");
  await issues.check();
  assert.equal(await fields.locator("tbody tr").count(),1);
  assert.match(await projected.innerText(),/Multiple sources/);
  await source.selectOption("GMCP · Room.Info.id");
  assert.match(await projected.innerText(),/Does not match local room #14/);
  await issues.uncheck();
  assert.equal(await projected.locator("td").nth(1).textContent(),"51");
  await page.click("#room-freeze");
  await compare.click();
  room('Room.Info {"num":14,"area":"Island"}');
  await page.waitForFunction(()=>current.roomData.gmcp.some(row=>row.value==="14"));
  assert.deepEqual((await projected.locator("td").allTextContents()).slice(0,3),["Room ID","51","—"]);
  assert.match(await projected.innerText(),/Source missing from the live sample/);
  await issues.check();
  await source.selectOption("GMCP · Room.Info.num");
  await fields.getByText(/No source issues/).waitFor();
  await issues.uncheck();
  assert.deepEqual((await projected.locator("td").allTextContents()).slice(0,3),["Room ID","13","14"]);
  await page.getByText("Reset sources",{exact:true}).click();
  assert.equal(await source.inputValue(),"");
  await source.selectOption("GMCP · Room.Info.id");
  await page.click("#room-freeze");
  assert.equal(await projected.locator("td").nth(1).textContent(),"—");
  await preview.click();
  await fields.getByText("14",{exact:true}).waitFor();
  const prepareReset=async()=>{
    await page.click("#room-freeze");
    await compare.click();
    await filter.fill("Island");
  };
  const checkReset=async()=>{
    await page.waitForSelector("#room-inspector:not([open])",{state:"attached"});
    await page.waitForFunction(()=>document.getElementById("room-filter").value==="" && !document.getElementById("room-fields").childElementCount);
    assert.equal(await fields.textContent(),"");
    assert.equal(await issues.isChecked(),false);
    assert.equal(await preview.getAttribute("aria-pressed"),"false");
    assert.equal(await page.textContent("#room-local"),"");
    assert.equal(await compare.getAttribute("hidden"),"");
    assert.equal(await page.getAttribute("#room-freeze","aria-pressed"),"false");
  };
  await prepareReset();
  await page.click("#room-inspector button:text-is('Close')");
  await checkReset();
  await inspect();
  await preview.click();
  assert.equal(await source.inputValue(),"");
  assert.equal(await projected.locator("td").nth(1).textContent(),"14");
  await source.selectOption("GMCP · Room.Info.num");
  await page.check("#room-live-terrain");
  await page.check("#room-live-scene");
  await page.check("#room-live-counts");
  await page.click("#room-save");
  await page.waitForFunction(()=>current.roomSources?.revision===1);
  // End-to-end source choice → negotiated packet → Rust scene → renderer.
  room('Room.Info {"num":14,"id":51,"terrain":"Ocean","timeOfDay":"evening","weather":"rain","players":["hidden-test-name"],"npcs":0}');
  await page.waitForFunction(()=>current.map?.perspective?.liveTerrain?.kit==="water" &&
    current.map.perspective.atmosphere?.light==="Dusk" && current.map.perspective.atmosphere?.weather==="Rain" &&
    document.querySelector("#perspective canvas[role=img]").getAttribute("aria-label")?.includes("water (live)") &&
    document.querySelector("#perspective summary").textContent.includes("1 player · 0 NPCs"));
  assert.deepEqual(await page.evaluate(()=>current.map.perspective.occupants), {
    players:1, npcs:0, playerSource:"GMCP · Room.Info.players", npcSource:"GMCP · Room.Info.npcs",
  });
  assert.ok(await page.evaluate(()=>!JSON.stringify([current.map,current.roomData]).includes("hidden-test-name")));
  room('Room.Info {"num":51,"id":14,"terrain":"Ocean","timeOfDay":"evening","weather":"rain","players":["hidden-test-name"],"npcs":0}');
  await page.waitForFunction(()=>!current.map?.perspective?.liveTerrain && !current.map?.perspective?.atmosphere && !current.map?.perspective?.occupants &&
    !document.querySelector("#perspective canvas[role=img]").getAttribute("aria-label")?.includes("(live)"));
  const settings=path.join(home,"room-sources.json");
  assert.deepEqual(JSON.parse(fs.readFileSync(settings,"utf8")),{
    revision:1,liveTerrain:true,liveScene:true,liveCounts:true,choices:{"Room ID":"GMCP · Room.Info.num"}
  });
  await page.click("#room-inspector button:text-is('Close')");
  await checkReset();
  await inspect();
  await preview.click();
  assert.equal(await source.inputValue(),"GMCP · Room.Info.num");
  assert.ok(await page.isChecked("#room-live-terrain"));
  assert.ok(await page.isChecked("#room-live-scene"));
  assert.ok(await page.isChecked("#room-live-counts"));
  await page.uncheck("#room-live-counts");
  await page.uncheck("#room-live-scene");
  await page.uncheck("#room-live-terrain");
  await page.getByText("Reset sources",{exact:true}).click();
  await page.click("#room-save");
  await page.waitForFunction(()=>current.roomSources?.revision===2);
  // A terrain field from a different protocol cannot follow a GMCP ID.
  await source.selectOption("GMCP · Room.Info.id");
  await issues.check();
  assert.match(await page.evaluate(()=>{
    const original=current.roomData;
    current.roomData={gmcp:original.gmcp,msdp:[{field:"Terrain",path:"ROOM_TERRAIN",value:"forest"}]};
    current.roomData.gmcp=original.gmcp.filter(row=>row.field!=="Terrain");
    RoomInspector.update();
    const text=document.querySelector("#room-fields").textContent;
    current.roomData=original;
    RoomInspector.update();
    return text;
  }),/Different feed from Room ID/);
  assert.deepEqual(JSON.parse(fs.readFileSync(settings,"utf8")),{revision:2,choices:{}});
  await preview.click();
  await prepareReset();
  await page.evaluate(()=>{
    current.profileGeneration++;
    RoomInspector.update();
    current.profileGeneration--;
    RoomInspector.update();
  });
  await checkReset();
  await inspect();
  await prepareReset();
  assert.ok(await page.evaluate(()=>{
    connected=false;
    RoomInspector.update();
    const disabled=document.getElementById("room-inspect").disabled;
    connected=true;
    RoomInspector.update();
    return disabled;
  }));
  await checkReset();
  await inspect();
  await prepareReset();
  socket.write(Buffer.from([255,251,1]));
  await checkReset();
  assert.ok(await page.isDisabled("#room-inspect"));
  assert.ok(await page.isDisabled("#review-output"));
  socket.write(Buffer.from([255,252,1]));
  await page.waitForSelector("#review-output:enabled",{state:"attached"});
  await review();
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#console-review",{state:"hidden"});
  assert.equal(await reading.textContent(),"");
  const flags=()=>diagnostic.split(/\r?\n/).filter(line=>line.startsWith("MudTab:"));
  assert.ok(flags().some(line=>line.endsWith(" 3")));
  const prior=flags().length;
  socket.write("Private input phase\r\n");
  await page.waitForFunction(()=>current.lines.some(row=>row.some(span=>span.text.includes("Private input phase"))));
  assert.equal(flags().length,prior);
  console.log("Room sources, comparison, filters, resume, escaping and reset checks passed");
} finally {
  child?.kill();
  child?.stderr.destroy();
  socket?.destroy();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
