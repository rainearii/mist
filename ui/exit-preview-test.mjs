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
    setRoomName(2,"Docks")
    addRoom(3,area); setRoomCoordinates(3,2,0,0); setRoomName(3,"Ferry")
    setExit(1,2,"n")
    setExitStub(3,"s",true)
    setExit(1,3,"e"); setDoor(1,"e",2)
    setExit(3,2,"e"); lockExit(3,"e",true)
  `);
  let socket, diagnostics="";
  server.on("connection", peer => {
    socket = peer;
    peer.resume();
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
  await page.waitForFunction(()=>current?.map?.rooms.length===3);
  const tools=page.locator("#room-tools");
  await page.click("#open-room-tools");
  await page.setViewportSize({width:320,height:340});
  await tools.locator("#room-exits summary").click();
  const dir=tools.locator("#exit-direction"), dest=tools.locator("#exit-destination");
  const reverse=tools.locator("#exit-reverse"), apply=tools.locator("#exit-apply");
  const preview=tools.locator("#exit-preview");
  assert.ok(await apply.isDisabled());
  await dest.evaluate(select=>{
    select.value="0";
    select.dispatchEvent(new Event("input"));
  });
  assert.match(await preview.innerText(), /Docks #2 → Unexplored stub/);
  await dest.selectOption("-1");
  assert.match(await preview.innerText(), /Docks #2 → Remove exit/);
  await dest.selectOption("3");
  assert.equal(await preview.innerText(),"Pier #1 · North\nDocks #2 → Ferry #3");
  await reverse.press("Space");
  assert.match(await preview.innerText(), /Ferry #3 · South\nUnexplored stub → Pier #1/);
  assert.ok(await tools.evaluate(el=>el.scrollWidth<=el.clientWidth && el.offsetHeight<=innerHeight));
  assert.equal(await page.evaluate(()=>current.map.rooms.find(r=>r.id===1).exits[0]),2);
  await dir.selectOption("3"); // East has a door.
  assert.ok(await dest.isDisabled() && await apply.isDisabled() && await reverse.isDisabled());
  assert.equal(await preview.textContent(),"");
  assert.match(await tools.locator("#exit-hint").innerText(),/Door/);
  await dir.selectOption("4");
  await dest.selectOption("3");
  assert.ok(await reverse.isDisabled()); // Ferry's east slot must be protected.
  await dir.selectOption("0");
  await dest.selectOption("3");
  assert.ok(!await reverse.isChecked());
  await reverse.check();
  await apply.press("Enter");
  await page.waitForFunction(()=>current.map.rooms.find(r=>r.id===1).exits[0]===3 &&
    current.map.rooms.find(r=>r.id===3).exits[5]===1);
  assert.deepEqual(errors,[]);
  console.log("Exit previews, protected slots and reciprocal edit passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
