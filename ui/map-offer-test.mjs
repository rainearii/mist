// The game's offer of a map, answered in a real page against a loopback game
// and web server. SHOTS=folder keeps screenshots.
import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import http from "node:http";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";
import { quit } from "./quit.mjs";

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-map-offer-"));
const xml = `<?xml version="1.0"?><map><areas><area id="1" name="Harbour"/></areas><rooms>
<room id="7" area="1" title="Quay"><coord x="0" y="0" z="0"/><exit direction="north" target="8"/></room>
<room id="8" area="1" title="Gate"><coord x="0" y="1" z="0"/></room></rooms></map>`;
const hits = [];
const web = http.createServer((request,response)=>{ hits.push(request.url); response.end(request.url==="/broken.xml"?"<map><rooms>":xml); });
const game = net.createServer();
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
let child, socket, diagnostic = "", errors = [];
async function until(check,message) {
  for (let i=0;i<200;i++) {
    if (check()) return;
    await pause(50);
  }
  throw Error(message);
}
async function start() {
  const peer = once(game,"connection");
  const env = {...process.env,HOME:home,MIST_SSH_CONFIG_DIR:path.join(home,"config")};
  for (const k of Object.keys(env)) if (k.startsWith("MUD_MCP_")) delete env[k];
  diagnostic = "";
  child = spawn(binary,["127.0.0.1",String(game.address().port),"--web","--no-browser","--home",path.join(home,"profile")],
    {env,stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk=>diagnostic+=chunk);
  await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostic),"No console");
  [socket] = await peer;
  socket.on("error",()=>{});
  socket.resume();
  socket.write(Buffer.from([255,251,201]));
  const page = await browser.newPage({viewport:{width:1100,height:760}});
  page.setDefaultTimeout(7000);
  page.on("pageerror",error=>errors.push(error));
  await page.goto(diagnostic.match(/Console: (\S+)/)[1]);
  await page.locator("#line:enabled").waitFor();
  return page;
}
async function stop(page) {
  const exited = once(child,"exit");
  await page.close();
  await quit(diagnostic);
  await exited;
  socket.destroy();
}
function offer(file) {
  const text = "Client.Map "+JSON.stringify({url:`http://127.0.0.1:${web.address().port}/${file}`});
  socket.write(Buffer.concat([Buffer.from([255,250,201]),Buffer.from(text),Buffer.from([255,240])]));
}
try {
  web.listen(0,"127.0.0.1");
  game.listen(0,"127.0.0.1");
  await Promise.all([once(web,"listening"),once(game,"listening")]);
  let page = await start();
  const panel = () => page.locator("#map-offer:popover-open");
  const answer = name => page.locator(`#map-offer-choices [data-answer=${name}]:not([aria-disabled])`);
  const gone = () => page.waitForFunction(()=>!document.querySelector("#map-offer").matches(":popover-open"));
  const menu = () => page.locator("#map-download");
  const log = text => page.locator("#log",{hasText:text}).waitFor();

  // No address, no menu action.
  await page.press("#line","Alt+m");
  await page.locator("#side:not([hidden])").waitFor();
  assert.ok(!await menu().isVisible());

  // The offer names the host, leaves the focus alone and downloads nothing.
  await page.focus("#line");
  offer("map.xml");
  await panel().waitFor();
  assert.equal(await page.evaluate(()=>document.activeElement.id),"line");
  assert.equal(await panel().getAttribute("role"),"dialog");
  let text = await panel().innerText();
  for (const wanted of ["The game offers a map of its world",`http://127.0.0.1:${web.address().port}`,"not protected"])
    assert.ok(text.includes(wanted),wanted+" missing from "+text);
  assert.ok(!text.includes("replace your own map") && !text.includes("proxy"));
  await answer("download").waitFor();
  await page.evaluate(()=>document.querySelector("#map-offer-choices [data-answer=download]").click());
  await pause(300);
  assert.ok(await panel().isVisible(),"A scripted click answered");
  await answer("never").click();
  await gone();
  assert.deepEqual(hits,[]);
  await stop(page);

  // “Never” is remembered, and the menu action still works.
  page = await start();
  offer("map.xml");
  await page.press("#line","Alt+m");
  await menu().waitFor();
  await pause(500);
  assert.ok(!await panel().isVisible(),"“Never” was forgotten");
  await page.evaluate(()=>document.getElementById("map-download").click());
  await pause(300);
  assert.ok(!await panel().isVisible(),"A scripted click opened the question");
  await menu().focus();
  await page.keyboard.press("Enter");
  await panel().waitFor();
  assert.equal(await page.evaluate(()=>document.activeElement.dataset.answer),"later");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await pause(200);
  assert.ok(await panel().isVisible(),"A key pressed at once answered");
  assert.deepEqual(hits,[]);
  await answer("download").click();
  await gone();
  await log("Rooms: 2.");
  assert.deepEqual(hits,["/map.xml"]);

  // Now the player has a map: say so, and keep it when the file is broken.
  offer("broken.xml");
  await panel().waitFor();
  text = await panel().innerText();
  assert.ok(text.includes("(rooms: 2)") && text.includes("saves a copy of yours first"),text);
  if (process.env.SHOTS) {
    await answer("download").waitFor();
    await page.screenshot({path:path.join(process.env.SHOTS,"map-offer.png")});
  }
  await answer("download").click();
  await log("your own map is unchanged");

  // A good one replaces it, after a backup.
  offer("map.xml");
  await pause(400);
  await menu().click();
  await answer("download").click();
  await log("map/map-before-download-1.dat");
  assert.ok(fs.readdirSync(path.join(home,"profile"),{recursive:true}).some(f=>f.endsWith("map-before-download-1.dat")));

  // Nothing about it while the game asks for a password.
  await menu().click();
  await panel().waitFor();
  socket.write(Buffer.from([255,251,1]));
  await gone();
  await menu().waitFor({state:"hidden"});
  socket.write(Buffer.from([255,252,1]));
  await panel().waitFor();
  await answer("later").click();
  await gone();
  assert.deepEqual(errors,[]);
  await stop(page);
  console.log("ok map offers");
} finally {
  child?.kill();
  await browser.close();
  game.close();
  web.close();
  fs.rmSync(home,{recursive:true,force:true});
}
