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
  const script = path.join(home, "areas.lua");
  fs.writeFileSync(script,`
    local a,b=addAreaName("Harbour"),addAreaName("Ferry Isle")
    addRoom(1,a); setRoomName(1,"Pier")
    addRoom(2,b); setRoomName(2,"Beach")
    addRoom(3,b); setRoomName(3,"Locked"); lockRoom(3,true)
    for id=4,44 do addRoom(id,b); setRoomName(id,"Jetty "..id) end
    setExit(1,2,"e")
    assert(setAreaGraphPosition(b,1,2))
    centerview(1)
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
  await page.locator(':is(#toggle,#toolbar [data-for="show-map"]):visible').click();
  await page.locator("#open-areas").click();
  await page.locator('#area-overview button[data-id="2"]').click();
  const rooms=page.locator("#area-rooms");
  await rooms.getByText("Beach #2").waitFor();
  assert.equal(await rooms.getByText("Locked #3").count(),0);
  assert.equal(await page.locator("#area-overview line.active").count(),1);
  await page.locator("#area-next").click();
  await rooms.getByText("Jetty 44 #44").waitFor();
  await page.locator("#area-prev").click();
  await rooms.getByText("Beach #2").click();
  await page.locator("#walk").waitFor();
  assert.equal(await page.locator("#area-browser").isVisible(),false);
  assert(!received.includes("east\r\n") && !received.includes("e\r\n"));
  assert.deepEqual(errors,[]);
  console.log("Area graph, room pages, locked room exclusion and route preview passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
