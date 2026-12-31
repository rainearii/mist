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
    addRoom(2,area); setRoomName(2,"Arch"); setRoomCoordinates(2,12,0,0)
    addRoom(3,area); setRoomName(3,"<b>Beacon</b>"); setRoomCoordinates(3,16,0,1)
    addRoom(4,area); setRoomName(4,"Prison"); setRoomCoordinates(4,17,0,1);lockRoom(4,true)
    addRoom(5,addAreaName("Other"));setRoomName(5,"Other Area")
    setExit(1,2,"e");setExit(2,3,"up");setExit(3,5,"east")
    tempExactMatchTrigger("rename",function() setRoomName(3,"Tower"); echo("Renamed") end)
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
  await page.waitForFunction(()=>current?.map?.rooms.length===1);
  await page.click("#atlas-open");
  const area=page.locator("#atlas-dialog");
  const canvas=page.locator("#atlas-canvas");
  await page.waitForFunction(()=>document.querySelector("#atlas-floor").options.length===2);
  assert.equal(await page.innerText("#atlas-status"),"4 rooms · 2 floors");
  assert.ok(await page.isDisabled("#atlas-previous"));
  await page.click("#atlas-repair");
  const review=page.locator("#atlas-review");
  await review.waitFor();
  assert.match(await review.innerText(),/#2 Arch · \(12, 0\) → \(1, 0\)/);
  assert.equal(await review.locator("input").count(),1);
  assert.ok(await page.isDisabled("#atlas-apply-repair"));
  await review.locator("input").check();
  await page.click("#atlas-apply-repair");
  await page.waitForFunction(()=>current.map.rooms.some(room=>room.id===2 && room.x===1));
  await page.click("#atlas-rollback");
  await page.waitForFunction(()=>current.map.rooms.length===1 && document.getElementById("atlas-rollback").hidden);
  assert.equal(await page.innerText("#atlas-status"),"Layout restored.");
  const image=()=>canvas.evaluate(el=>el.toDataURL());
  const initial=await image();
  await canvas.press("ArrowLeft");
  assert.ok((await image())!==initial);
  await canvas.press("Home");
  assert.ok((await image())===initial);
  await page.click("#atlas-in");
  assert.ok((await image())!==initial);
  await page.click("#atlas-labels");
  await page.fill("#atlas-text","Harbour");
  await canvas.click({position:{x:65,y:90}});
  assert.notEqual(await page.inputValue("#atlas-y"),"0");
  await page.fill("#atlas-x","1.25");
  await page.fill("#atlas-y","-1");
  await page.click("#atlas-apply");
  await page.waitForFunction(()=>current.map.labels.some(l=>l.text==="Harbour" && l.x===1.25));
  await page.click("#atlas-labels");
  await page.selectOption("#atlas-mark","0");
  await page.fill("#atlas-text","Pier gate");
  await page.click("#atlas-apply");
  await page.waitForFunction(()=>current.map.labels.some(l=>l.text==="Pier gate"));
  await page.click("#atlas-labels");
  await page.selectOption("#atlas-mark","0");
  await page.click("#atlas-remove");
  assert.ok(await page.isVisible("#atlas-editor"));
  await page.click("#atlas-remove");
  await page.waitForFunction(()=>!current.map.labels.length);
  assert.equal(received,"");
  await page.selectOption("#atlas-floor","1");
  await page.click("#atlas-previous");
  assert.equal(await page.inputValue("#atlas-floor"),"0");
  await page.click("#atlas-next");
  assert.equal(await page.inputValue("#atlas-floor"),"1");
  assert.ok(await page.isDisabled("#atlas-route"));
  await page.selectOption("#atlas-list","4");
  assert.ok(await page.isDisabled("#atlas-route"));
  await page.click("#atlas-here");
  assert.equal(await page.inputValue("#atlas-floor"),"0");
  await page.locator("#atlas-detail button").first().click();
  assert.match(await page.innerText("#atlas-detail"),/Arch/);
  await page.fill("#atlas-filter","BEAC");
  await page.press("#atlas-filter","Enter");
  assert.equal(await page.inputValue("#atlas-floor"),"1");
  assert.equal(await page.innerText("#atlas-detail b"),"#3 <b>Beacon</b>");
  await page.click("#atlas-previous");
  assert.match(await page.innerText("#atlas-detail"),/Arch/);
  assert.equal(await page.inputValue("#atlas-floor"),"0");
  await page.click("#atlas-next");
  assert.equal(await page.inputValue("#atlas-floor"),"1");
  assert.ok(await page.isDisabled("#atlas-next"));
  socket.write("rename\r\n");
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Renamed"));
  await page.click("#atlas-route");
  await page.getByText("Map unavailable or changed. Refresh the area.").waitFor();
  assert.ok(await area.isVisible());
  await page.click("#atlas-refresh");
  await page.getByText("4 rooms · 2 floors").waitFor();
  await page.fill("#atlas-filter","Tower");
  await page.press("#atlas-filter","Enter");
  await page.click("#atlas-route");
  await area.waitFor({state:"hidden"});
  await page.waitForFunction(()=>current?.walk?.status==="preview");
  assert.deepEqual(await page.evaluate(()=>current.walk.rooms),[1,2,3]);
  assert.equal(received,"");
  await page.click("#atlas-open");
  assert.ok(await page.isDisabled("#atlas-previous"));
  await page.click("#atlas-go");
  await page.waitForFunction(()=>document.querySelector("#atlas-matches").options.length===3);
  await page.selectOption("#atlas-matches","1");
  await page.locator("#atlas-detail b").getByText("Other Area").waitFor();
  assert.ok(!await page.isVisible("#atlas-labels"));
  await page.click("#atlas-here");
  await page.locator("#atlas-detail b").getByText("Pier").waitFor();
  await page.fill("#atlas-query","tower");
  await page.press("#atlas-query","Enter");
  await page.waitForFunction(()=>document.querySelector("#atlas-matches").options.length===2);
  await page.selectOption("#atlas-matches","0");
  await page.locator("#atlas-detail b").getByText("Tower").waitFor();
  await page.locator("#atlas-detail button").getByText("Area #").click();
  await page.locator("#atlas-detail b").getByText("Other Area").waitFor();
  await page.click("#atlas-previous");
  await page.locator("#atlas-detail b").getByText("Tower").waitFor();
  await page.click("#atlas-labels");
  assert.ok(await page.isDisabled("#atlas-next"));
  await page.click("#atlas-labels");
  await page.click("#atlas-next");
  await page.locator("#atlas-detail b").getByText("Other Area").waitFor();
  await page.click("#atlas-previous");
  await page.locator("#atlas-detail b").getByText("Tower").waitFor();
  await page.click("#atlas-here");
  assert.ok(await page.isDisabled("#atlas-next"));
  await page.click("#atlas-previous");
  await page.locator("#atlas-detail button").getByText("Area #").click();
  await page.locator("#atlas-detail b").getByText("Other Area").waitFor();
  assert.equal(await page.evaluate(()=>current.map.rooms.find(r=>r.current).id),1);
  await page.click("#atlas-route");
  await area.waitFor({state:"hidden"});
  await page.waitForFunction(()=>current.walk.rooms?.length===4);
  assert.deepEqual(await page.evaluate(()=>current.walk.rooms),[1,2,3,5]);
  assert.equal(received,"");
  // Full-size survey. All but one connection lie far to the right of
  // the focused player. The one crossing the viewport must survive culling.
  const rooms=Array.from({length:8192},(_,i)=>({
    id:i+1,name:"Room "+(i+1),x:i===0?0:i===1?-500:i+500,y:0,z:0,
    color:"#aabbcc",environment:0,locked:false,weight:1,
    exits:i>0 && i<8191?[["east",i+2,1]]:[],
  }));
  await page.route("**/atlas",route=>route.fulfill({json:{
    rooms,name:"Dense",truncated:false,labels:null,revision:"test",
    // Both custom exits start and end far to the right. Only the first
    // bends through the player view. The other extends past all rooms.
    paths:[3,4].map(id=>({id,dir:"east",stamp:"test",stroke:{
      style:1,color:"#ffeebb",arrow:false,
      points:[id===3?[0,1]:[504,20000],[rooms[id].x,0]],
    }})),
  }}));
  await page.click("#atlas-open");
  await page.getByText("8192 rooms · 1 floor",{exact:true}).waitFor();
  await page.click("#atlas-here");
  const counts=await canvas.evaluate(el=>{
    const ctx=el.getContext("2d");
    const original=ctx.lineTo;
    let lines=0,minY=Infinity;
    ctx.lineTo=function(...args){lines++;minY=Math.min(minY,args[1]);original.apply(this,args);};
    const mutations=new MutationObserver(()=>{});
    mutations.observe(el,{attributes:true,attributeFilter:["width","height"]});
    el.dispatchEvent(new KeyboardEvent("keydown",{key:"ArrowRight"}));
    const focused=lines;
    lines=0;
    el.dispatchEvent(new KeyboardEvent("keydown",{key:"Home"}));
    const resized=mutations.takeRecords().length;
    mutations.disconnect();
    ctx.lineTo=original;
    return {focused,overview:lines,resized,fits:minY>=0};
  });
  // Zoomed out, the rooms cover all exits but the long one and the two bent paths.
  assert.deepEqual(counts,{focused:3,overview:5,resized:0,fits:true});
  socket.write(Buffer.from([255,251,1]));
  await area.waitFor({state:"hidden"});
  assert.ok(await page.isDisabled("#atlas-open"));
  assert.deepEqual(errors,[]);
  console.log("Area pan, zoom, floor navigation, cross-floor and cross-area search, route previews and stale destination checks passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
