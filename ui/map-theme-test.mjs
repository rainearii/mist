// The side map and the atlas: their own marks, pale labels and pale lines stay readable on a light ground,
// and both are painted anew when the theme changes. The game's room colors stay.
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
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-map-theme-"));
const script = path.join(home,"map.lua");
fs.writeFileSync(script,`
local area = addAreaName("Docks")
setCustomEnvColor(300,90,60,200,255)
for i = 1,3 do addRoom(i) setRoomArea(i,area) setRoomName(i,"Pier "..i) setRoomCoordinates(i,i*2,0,0) setRoomEnv(i,300) end
lockRoom(3,true)
setExit(1,2,"east") setExit(2,1,"west")
-- Pale without a background, and yellow on a dark one of its own.
createMapLabel(area,"MMMM",1,3,0,250,250,250,0,0,0,30,40,true,false,"",255,0)
createMapLabel(area,"MMMM",1,-2,0,250,250,10,20,20,90,30,40,true,false,"",255,255)
-- Pale lines: a custom exit and a path.
addRoom(4) setRoomArea(4,area) setRoomCoordinates(4,2,-2,0) setExit(1,4,"south")
addCustomLine(1,{{3,-1,0},{2,-2,0}},"south","solid line",{255,255,255},false)
addMapPath("way",{2,3},{color={0,255,255,255},width=4})
centerview(1)`);
const server = net.createServer(s => { s.on("error",()=>{}); s.resume(); });
let child;
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  child = spawn(process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client"),
    ["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home,"--script",script],
    {env:{...process.env,MIST_UI_THEME:"auto"},stdio:["ignore","ignore","pipe"]});
  let text = "";
  child.stderr.on("data",chunk => text += chunk);
  for (let i=0; i<400 && !text.includes("Console: "); i++) await pause(50);
  const page = await browser.newPage({viewport:{width:1200,height:850},colorScheme:"dark"});
  page.setDefaultTimeout(7000);
  if (process.env.BREAK) {
    const [file,from,to] = JSON.parse(process.env.BREAK);
    await page.route("**/"+file,async route => {
      const was = await (await route.fetch()).text();
      assert.equal(was.split(from).length,2,"the break must fit once");
      await route.fulfill({body:was.replace(from,to),contentType:"text/javascript"});
    });
  }
  await page.goto(text.match(/Console: (\S+)/)[1]);
  await page.waitForFunction(() => current?.map?.rooms.some(room => room.current));
  // Which of these colors a canvas shows. Edges are blended, so only whole pixels count.
  const shows = (canvas,colors) => page.evaluate(([canvas,colors]) => {
    const node = document.querySelector(canvas);
    const {data} = node.getContext("2d").getImageData(0,0,node.width,node.height);
    const count = {};
    for (let i=0; i<data.length; i+=4) if (data[i+3]===255) {
      const c = "#"+[data[i],data[i+1],data[i+2]].map(v => v.toString(16).padStart(2,"0")).join("");
      count[c] = (count[c] ?? 0)+1;
    }
    return colors.filter(c => count[c]>=4);
  },[canvas,colors]);
  const game = ["#5a3cc8","#fafa0a","#14145a"]; // the rooms, the label with its background
  const lines = ["#939393","#00a4a4"]; // the same white and cyan, darker
  const sides = {
    "#map":{dark:["#fafafa","#fbd695","#ffffff","#00ffff"],light:["#192934","#a86400",...lines]},
    "#atlas-canvas":{dark:["#fafafa","#fbd695","#ff9777","#ffffff","#00ffff"],light:["#192934","#a86400","#b8322a",...lines]},
  };
  async function check(canvas,theme) {
    await page.waitForFunction(v => document.documentElement.dataset.theme===v,theme);
    await pause(150);
    const {[theme]:want,[theme==="dark" ? "light" : "dark"]:not} = sides[canvas];
    if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,`map-${canvas.slice(1)}-${theme}.png`)});
    assert.deepEqual(await shows(canvas,[...game,...want,...not]),[...game,...want],canvas+" "+theme);
  }
  // Nothing but the theme changes here, so the last checks need the repaint.
  const both = async canvas => {
    for (const theme of ["dark","light","dark"]) {
      await page.emulateMedia({colorScheme:theme});
      await check(canvas,theme);
    }
  };
  await page.evaluate(() => { if (el("side").hidden) el("show-map").click(); });
  await both("#map");
  // A pale color for all exits.
  await page.emulateMedia({colorScheme:"light"});
  await page.waitForFunction(() => document.documentElement.dataset.theme==="light");
  await page.evaluate(() => { current.map.exitColor = "#ffff00"; drawMap(); });
  assert.deepEqual(await shows("#map",["#ffff00","#989800"]),["#989800"],"exits");
  await page.evaluate(() => el("atlas-open").click());
  await page.waitForSelector("#atlas-dialog[open]");
  await both("#atlas-canvas");
  console.log("Map in both themes: PASS");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true,force:true});
}
