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
  const script = path.join(home, "lines.lua");
  fs.writeFileSync(script,`
    local area=addAreaName("Coast")
    addRoom(1,area); setRoomName(1,"Pier"); centerview(1)
    addRoom(2,area); setRoomCoordinates(2,3,0,0)
    setExit(1,2,"e"); setExit(2,1,"w")
    setBorderTop(180)
    createMapper(600,0,190,180)
    assert(addCustomLine(1,{{0,2,0},{3,2,0},{3,0,0}},"east","dash dot dot line",{255,0,205},true))
    tempExactMatchTrigger("change",function()
        assert(addCustomLine(1,2,"east","solid line",{255,0,205},false))
    end)
    tempExactMatchTrigger("clear",function() removeCustomLine(1,"east") end)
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
  await page.locator("#embedded-map").waitFor();
  if (!(await page.locator("#side").isVisible())) await page.locator(':is(#toggle,#toolbar [data-for="show-map"]):visible').click();
  await page.click("#second-map");
  const ink = async () => page.evaluate(() => ["map","embedded-map"].map(id=>{
    const c=document.getElementById(id);
    const {width:w,height:h}=c;
    if(!w||!h) return null;
    const data=c.getContext("2d").getImageData(0,0,w,h).data;
    const step=Math.min(w,h)/10;
    let top=0,middle=0;
    for(let y=0;y<h;y++) for(let x=0;x<w;x++) {
      const i=4*(y*w+x);
      if(data[i]<235||data[i+1]>25||data[i+2]<175||data[i+3]<150) continue;
      if(y<h/2-step*1.5) top++;
      if(Math.abs(y-h/2)<2 && x>w/2+step && x<w/2+2*step) middle++;
    }
    return {top,middle};
  }));
  await until(async()=> (await ink()).every(n=>n && n.top>12 && n.middle===0));
  socket.write("change\r\n");
  await until(async()=> (await ink()).every(n=>n && n.top===0 && n.middle>6));
  socket.write("clear\r\n");
  await until(async()=> (await ink()).every(n=>n && !n.top && !n.middle));
  await page.click("#atlas-open");
  const edit=page.getByRole("button",{name:"Line e",exact:true});
  await edit.click();
  await page.selectOption("#atlas-pattern",{label:"Dotted"});
  await page.fill("#atlas-ink","#cc3388");
  await page.click("#atlas-canvas",{position:{x:310,y:176}});
  await page.click("#atlas-save-line");
  await page.waitForFunction(()=>current.map.customLines.some(l=>l.style==="dot" && l.arrow &&
    l.color.toLowerCase()==="#cc3388" && l.points.length===3));
  await edit.click();
  await page.click("#atlas-straight");
  await page.uncheck("#atlas-arrow");
  await page.click("#atlas-save-line");
  await page.waitForFunction(()=>current.map.customLines.some(l=>!l.arrow && l.points.length===2));
  await edit.click();
  await page.click("#atlas-clear-line");
  await page.click("#atlas-clear-line");
  await page.waitForFunction(()=>!current.map.customLines.length);
  await page.click("#atlas-close");
  await page.click("#open-room-tools");
  await page.click("#room-undo");
  await page.waitForFunction(()=>current.map.customLines.length===1);
  assert.equal(received,"");
  assert.deepEqual(errors,[]);
  console.log("Sidebar and embedded custom paths, redraw and removal passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
