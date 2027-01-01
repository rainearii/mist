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
    addRoom(10,area); setRoomCoordinates(10,-12,8,3)
    tempExactMatchTrigger("full",function() enableMapInfo("Full") end)
    setExitStub(1,"e",true)
    tempExactMatchTrigger("explored",function() setExitStub(1,"e",false) end)
    tempExactMatchTrigger("glow",function()
      assert(highlightRoom(1,255,0,184,255,0,184,1.5,255,255))
    end)
    tempExactMatchTrigger("door",function()
      unHighlightRoom(1)
      addRoom(2,area); setRoomCoordinates(2,1,0,0); setExit(1,2,"e")
      assert(setDoor(1,"e",2))
    end)
    tempExactMatchTrigger("open",function() assert(setDoor(1,"e",1)) end)
    tempExactMatchTrigger("lock",function() assert(lockExit(1,"e",true)) end)
    registerMapInfo("status",function(id,n,a,display)
      assert(a==area and display==area)
      return "Tide at "..getRoomName(id).." / "..n,true,true,20,180,255
    end)
    enableMapInfo("status")
    tempExactMatchTrigger("hide",function() disableMapInfo("status") end)
    tempExactMatchTrigger("show",function() enableMapInfo("status") end)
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
  const page=await browser.newPage({colorScheme:"dark",viewport:{width:1180,height:760}});
  const errors=[];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
  const chart=page.locator("#map");
  const shown=async()=> (await chart.getAttribute("aria-label"))?.includes("Tide at Pier / 0");
  await until(shown);
  assert.match(await chart.getAttribute("aria-label"),/Unexplored: east/);
  socket.write("full\r\n");
  await until(async()=> (await chart.getAttribute("aria-label")).includes("X -12..0  Y 0..8  Z 0..3"));
  const pixels = () => chart.evaluate(canvas => {
    const {width:w,height:h}=canvas;
    const step=Math.min(w,h)/10;
    return [...canvas.getContext("2d").getImageData(w/2+step*0.5,h/2-3,step*0.2,6).data];
  });
  const before=await pixels();
  socket.write("explored\r\n");
  await until(async()=>!(await chart.getAttribute("aria-label")).includes("Unexplored"));
  assert.notDeepEqual(await pixels(),before,"east exit stub must actually paint on the map");
  socket.write("hide\r\n");
  await until(async()=>!(await shown()));
  socket.write("show\r\n");
  await until(shown);
  const state = async text => (await chart.getAttribute("aria-label")).includes(text);
  const hasColor = async rgb => chart.evaluate((canvas, rgb) => {
    const {width:w,height:h}=canvas;
    const step=Math.min(w,h)/10;
    const data=canvas.getContext("2d").getImageData(w/2,h/2-step,step,step*2).data;
    for(let i=0;i<data.length;i+=4) {
      if(rgb.every((value,j)=>Math.abs(value-data[i+j])<5) && data[i+3]>220) return true;
    }
    return false;
  },rgb);
  socket.write("glow\r\n");
  await until(()=>state("Highlighted"));
  assert.ok(await hasColor([255,0,184]));
  socket.write("door\r\n");
  await until(()=>state("east closed door"));
  assert.ok(!await state("Highlighted") && !await hasColor([255,0,184]));
  assert.ok(await hasColor([255,209,130]));
  socket.write("open\r\n");
  await until(()=>state("east open door"));
  assert.ok(await state("e to"));
  socket.write("lock\r\n");
  await until(()=>state("route locked"));
  assert.ok(!await state("e to"));
  assert.ok(await hasColor([255,133,133]));
  assert.equal(received,"");
  assert.deepEqual(errors,[]);
  console.log("Live map information and visibility controls passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
