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
  fs.writeFileSync(script,`
    local area=addAreaName("Coast")
    addRoom(1,area); setRoomName(1,"Pier"); centerview(1)
    addRoom(2,area); setRoomCoordinates(2,1,0,0)
    setExit(1,2,"w"); setExit(2,1,"e")
    tempExactMatchTrigger("block",function()
      addRoom(10,area); setRoomCoordinates(10,0,-1,0)
    end)
    tempExactMatchTrigger("rename",function() setRoomName(2,"Changed") end)
    tempExactMatchTrigger("revised",function() setRoomName(2,"Revised") end)
    tempExactMatchTrigger("hide",function() hideMapMenuItem("createRoom") end)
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
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
  await page.waitForFunction(()=>current?.map?.rooms.length===2);
  const tools=page.locator("#room-tools");
  const choose=async()=>{
    await page.click("#open-room-tools");
    await tools.locator("#create-room summary").click();
  };
  const position=tools.locator("#create-position"), link=tools.locator("#create-link");
  const apply=tools.locator("#create-apply");
  await choose();
  assert.ok(await apply.isDisabled());
  assert.equal(await position.locator("option").count(),7);
  await position.selectOption("4"); // West already leads east
  assert.ok(await link.isDisabled());
  await position.selectOption("0");
  await tools.locator("#create-name").fill("North tower");
  await link.selectOption("both");
  await apply.click();
  await page.waitForFunction(()=>current.map.rooms.some(r=>r.name==="North tower"));
  const tower=await page.evaluate(()=>current.map.rooms.find(r=>r.name==="North tower"));
  assert.deepEqual([tower.id,tower.x,tower.y,tower.exits[5]],[3,0,1,1]);
  assert.equal(await page.evaluate(()=>current.map.rooms.find(r=>r.id===1).exits[0]),3);
  await choose();
  await position.selectOption("5");
  await tools.locator("#create-name").fill("Stale proposal");
  socket.write("block\r\n");
  await page.waitForFunction(()=>current.map.rooms.some(r=>r.id===10));
  await apply.click();
  await tools.waitFor({state:"hidden"});
  await page.waitForFunction(()=>document.querySelector("#notice").textContent.includes("Map changed"));
  await choose();
  await position.selectOption("7");
  await tools.locator("#create-name").fill("Cove");
  await apply.click();
  await page.waitForFunction(()=>current.map.rooms.some(r=>r.name==="Cove" && r.exits.every(v=>v===-1)));
  // Select the player and an adjacent room on the canvas.
  const canvas=page.locator("#map");
  for (const n of [0,1]) {
    const position=await canvas.evaluate((el,n)=>({
      x:el.clientWidth/2+n*Math.min(el.clientWidth,el.clientHeight)*mapZoom/1000,
      y:el.clientHeight/2,
    }),n);
    await canvas.click({position,modifiers:["Shift"]});
    await page.waitForFunction(n=>current.map.selected.length===n+1,n);
  }
  await page.click("#open-room-tools");
  await page.click("#layout-review summary");
  assert.match(await page.innerText("#layout-list"),/#2 .*→ \(-1, 0\)/);
  await page.click("#layout-apply");
  await page.waitForFunction(()=>current.map.rooms.some(r=>r.id===2 && r.x===-1));
  await page.click("#open-room-tools");
  assert.match(await page.innerText("#room-undo"),/layout repair/);
  await page.click("#room-undo");
  await page.waitForFunction(()=>current.map.rooms.some(r=>r.id===2 && r.x===1) && !current.map.undo);
  await page.click("#open-room-tools");
  assert.ok(await page.isHidden("#room-removal")); // Selection includes the player.
  await page.fill("#batch-y","1");
  assert.ok(await page.isDisabled("#batch-apply"));
  assert.match(await page.innerText("#batch-hint"),/occupied/);
  await page.fill("#batch-y","0");
  await page.fill("#batch-weight","7");
  socket.write("rename\r\n");
  await page.waitForFunction(()=>current.map.rooms.some(r=>r.name==="Changed"));
  await page.click("#batch-apply");
  await tools.waitFor({state:"hidden"});
  assert.match(await page.innerText("#notice"),/Selected rooms changed/);
  await page.click("#open-room-tools");
  await page.fill("#batch-x","1");
  await page.fill("#batch-weight","5");
  await page.fill("#batch-env","99");
  await page.selectOption("#batch-lock","yes");
  await page.click("#batch-apply");
  await page.waitForFunction(()=>[1,2].every(id=>current.map.rooms.some(r=>r.id===id && r.x===id &&
    r.edit.weight===5 && r.edit.locked && r.environment===99)));
  await page.click("#map-clear");
  await page.waitForFunction(()=>!current.map.selected.length);
  const nextRoom = await canvas.evaluate(el => ({
    x:el.clientWidth/2+Math.min(el.clientWidth,el.clientHeight)*mapZoom/1000,
    y:el.clientHeight/2,
  }));
  await canvas.click({position:nextRoom,modifiers:["Shift"]});
  await page.waitForFunction(()=>current.map.selected.length===1 && current.map.selected[0]===2);
  const review = async () => {
    await page.click("#open-room-tools");
    await page.click("#room-removal summary");
    assert.ok(await page.isDisabled("#remove-apply"));
    assert.match(await page.innerText("#remove-impact"),/Other rooms affected: 1/);
    await page.check("#remove-check");
  };
  await review();
  socket.write("revised\r\n");
  await page.waitForFunction(()=>current.map.rooms.some(r=>r.name==="Revised"));
  await page.click("#remove-apply");
  await tools.waitFor({state:"hidden"});
  assert.match(await page.innerText("#notice"),/Selected rooms or exits changed/);
  await review();
  assert.match(await page.innerText("#remove-list"),/Revised/);
  await page.click("#remove-apply");
  await page.waitForFunction(()=>!current.map.selected.length && !current.map.rooms.some(r=>r.id===2));
  assert.ok(!(await page.evaluate(()=>current.map.rooms.find(r=>r.id===1).exits.includes(2))));
  await page.click("#open-room-tools");
  assert.match(await page.innerText("#room-undo"),/Undo last room deletion/);
  await page.click("#room-undo");
  await page.waitForFunction(()=>current.map.rooms.some(r=>r.id===2 && r.name==="Revised") && !current.map.undo);
  assert.ok(await page.evaluate(()=>current.map.rooms.find(r=>r.id===1).exits.includes(2)));
  socket.write("hide\r\n");
  await page.waitForFunction(()=>!current.map.freeCells);
  await page.click("#open-room-tools");
  assert.ok(await tools.locator("#create-room").isHidden());
  assert.ok(!received.includes("Cove"));
  assert.deepEqual(errors,[]);
  console.log("Room creation, reciprocal links, stale positions, guarded deletion and menu visibility passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
