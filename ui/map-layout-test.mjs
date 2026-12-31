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
import { quit } from "./quit.mjs";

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
let socket;
try {
  const script=path.join(home,"mapper.lua");
  fs.writeFileSync(script,`
    -- The second run starts with the map the first one saved.
    local area=getAreaTable()["Mainland"] or addAreaName("Mainland")
    addRoom(1,area);setRoomName(1,"Center of Town");centerview(1)
    setBorderLeft(180);setBorderBottom(110)
    createMapper(710,0,600,800)
    setMapBackgroundColor(0,0,0,0)
    tempExactMatchTrigger("left",function() createMapper(0,0,400,800) end)
    tempExactMatchTrigger("margin",function() createMapper(0,0,180,800) end)
    tempExactMatchTrigger("top",function() createMapper(0,0,1600,140) end)
    tempExactMatchTrigger("bottom",function() createMapper(0,410,1600,350) end)
    tempExactMatchTrigger("full",function() createMapper(0,0,2000,1600) end)
    tempExactMatchTrigger("right",function() createMapper(710,0,600,800) end)
  `);
  server.on("connection",peer=>{socket=peer;peer.resume();});
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  for(const pass of [1,2]){
    let diagnostics="";
    child=spawn(binary,["127.0.0.1",String(server.address().port),"--web","--home",home,"--script",script],
      {stdio:["ignore","ignore","pipe"]});
    child.stderr.on("data",chunk=>diagnostics+=chunk.toString());
    await until(()=>socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
    const page=await browser.newPage({viewport:{width:1280,height:800}});
    const errors=[];
    page.on("pageerror",e=>errors.push(e.message));
    page.setDefaultTimeout(5000);
    await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
    const map=page.locator("#embedded-map");
    await map.waitFor();
    const rect=()=>page.evaluate(()=>{
      const box=id=>document.getElementById(id).getBoundingClientRect().toJSON();
      const log=box("log"),map=box("embedded-map"),surface=box("surface");
      return {log,map,surface,separate:log.right<=map.left||log.left>=map.right||log.top>=map.bottom||log.bottom<=map.top};
    });
    const clear=async check=>until(async()=>{const r=await rect();return r.separate && r.map.width>0 && r.log.width>0 && check(r);});
    const right=()=>clear(({log,map,surface})=>log.right<=map.left && log.left===surface.left+180 && log.bottom===surface.bottom-110);
    if(pass===1){
      assert.equal((await rect()).separate,false);
      await page.press("#line","Alt+p");
      await page.click("#pref-map");
      await page.check('[name=avoidMap]');
      await page.click("#display-save");
      await page.waitForSelector("#display",{state:"hidden"});
      await right();
      assert.ok(JSON.parse(fs.readFileSync(path.join(home,"display.json"))).interface.avoidMap);
      // Lines break at the width of the log when they arrive.
      const describe=async place=>{
        socket.write((`A long description of the ${place}. `.repeat(7)+"\r\n").repeat(30)+`end ${place}\r\n`);
        await page.locator("#log").getByText(`end ${place}`).waitFor();
        return page.locator("#log").evaluate((log,place)=>{
          const ends=[...log.children].filter(row=>row.textContent.includes(place)).map(row=>{
            const range=document.createRange();
            range.selectNodeContents(row);
            return range.getBoundingClientRect().right;
          });
          return {end:Math.max(...ends),rows:ends.length};
        },place);
      };
      const before=await describe("square");
      assert.ok(before.end<=(await rect()).map.left && before.rows>60);
      const resized=page.waitForResponse(r=>r.request().postData()?.includes('"type":"resize"'));
      await page.locator("#menu-console").evaluate(button=>button.click());
      await until(async()=>!await map.isVisible() && (await rect()).log.width===1280);
      await resized;
      const wide=await describe("market");
      assert.ok(wide.rows<before.rows && wide.end>before.end);
      await page.locator("#menu-console").evaluate(button=>button.click());
      await right();
      const toggle=async()=>{await page.click("#window-menu summary");await page.click("#hide-package-map");};
      await toggle();
      await until(async()=>!await map.isVisible() && (await rect()).log.width===1100);
      await toggle();
      await right();
      socket.write("margin\r\n");
      await clear(({log,map})=>map.width===180 && log.left===map.right);
      socket.write("left\r\n");
      await clear(({log,map})=>map.width===400 && log.left>=map.right);
      socket.write("top\r\n");
      await clear(({log,map})=>map.height===140 && log.top>=map.bottom);
      socket.write("bottom\r\n");
      await clear(({log,map})=>map.height===350 && log.bottom<=map.top);
      socket.write("full\r\n");
      await clear(({log,map})=>map.width>450 && log.width>450 && log.right<=map.left);
      await page.setViewportSize({width:550,height:810});
      await clear(({log,map})=>log.height>180 && map.height>180 && log.bottom<=map.top);
      await page.setViewportSize({width:1280,height:800});
      await clear(({log,map})=>map.width>450 && log.width>450 && log.right<=map.left);
      socket.write("right\r\n");
      await right();
      await page.waitForFunction(()=>{const log=document.querySelector("#log");return log.scrollHeight-log.clientHeight-log.scrollTop<5;});
    } else await right();
    assert.deepEqual(errors,[]);
    const exited=once(child,"exit");
    await quit(diagnostics);
    await exited;
    await page.close();
    socket=child=null;
  }
  console.log("Package mapper clearance, all four edges, profile borders, small windows, restoration and restart passed");
} finally {
  child?.kill();
  socket?.destroy();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true,force:true});
}
