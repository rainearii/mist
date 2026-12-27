// The game's offer to install a package, answered in a real page against a
// loopback game and web server. SHOTS=folder keeps a screenshot.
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
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-offer-"));
const xml = `<MudletPackage version="1.001"><ScriptPackage><Script isActive="yes" isFolder="no"><name>boot</name>
<script>tempExactMatchTrigger("Check package",function() send("package-working",false) end)</script></Script></ScriptPackage></MudletPackage>`;
const hits = [];
const web = http.createServer((request,response)=>{ hits.push(request.url); response.end(xml); });
const game = net.createServer();
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
let child, socket, diagnostic = "", received = "", errors = [];
async function until(check,message) {
  for (let i=0;i<200;i++) {
    if (check()) return;
    await pause(50);
  }
  throw Error(message);
}
async function start(...extra) {
  const peer = once(game,"connection");
  const env = {...process.env,HOME:home,MIST_SSH_CONFIG_DIR:path.join(home,"config")};
  for (const k of Object.keys(env)) if (k.startsWith("MUD_MCP_")) delete env[k];
  diagnostic = received = "";
  child = spawn(binary,["127.0.0.1",String(game.address().port),"--web","--no-browser","--home",path.join(home,"profile"),...extra],
    {env,stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk=>diagnostic+=chunk);
  await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostic),"No console");
  [socket] = await peer;
  socket.on("error",()=>{});
  socket.on("data",chunk=>received+=chunk.toString("latin1"));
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
function offer(name,extra={},scheme="http") {
  const text = "Client.GUI "+JSON.stringify({version:"1",url:`${scheme}://127.0.0.1:${web.address().port}/${name}.xml`,...extra});
  socket.write(Buffer.concat([Buffer.from([255,250,201]),Buffer.from(text),Buffer.from([255,240])]));
}
try {
  web.listen(0,"127.0.0.1");
  game.listen(0,"127.0.0.1");
  await Promise.all([once(web,"listening"),once(game,"listening")]);
  let page = await start();
  const panel = () => page.locator("#package-offer:popover-open");
  const answer = name => page.locator(`#package-offer-choices [data-answer=${name}]:not([aria-disabled])`);
  const gone = () => page.waitForFunction(()=>!document.querySelector("#package-offer").matches(":popover-open"));

  // Typing for the game keeps the focus and answers nothing.
  await page.focus("#line");
  offer("typing",{version:"2.1",description:"<b>Shows</b> your health"});
  await panel().waitFor();
  await page.keyboard.type("look");
  await page.keyboard.press("Enter");
  await until(()=>received.includes("look\r\n"),"The command did not reach the game");
  assert.ok(await panel().isVisible());
  assert.equal(await page.evaluate(()=>document.activeElement.id),"line");
  const text = await panel().innerText();
  for (const wanted of ["typing","Version 2.1","127.0.0.1","The game describes it like this","<b>Shows</b> your health",
    "not protected","run scripts on this computer"]) assert.ok(text.includes(wanted),wanted+" missing from "+text);
  assert.deepEqual(await panel().locator("bdi").allTextContents(),["typing","2.1",`http://127.0.0.1:${web.address().port}`]);
  assert.ok(!text.includes("proxy"));
  assert.equal(await page.locator("#package-offer-choices [data-answer=always]").count(),0,"plain http offered “always”");
  // A page script is not the player.
  await answer("once").waitFor();
  await page.evaluate(()=>document.querySelector("#package-offer-choices [data-answer=once]").click());
  await pause(300);
  assert.ok(await panel().isVisible(),"A scripted click answered");
  assert.equal(hits.length,0,"Downloaded before the answer");
  await answer("later").click();
  await gone();
  offer("typing",{version:"2.1"});
  await pause(500);
  assert.ok(!await panel().isVisible(),"Asked again after “Not this time”");

  // With nothing focused the safe choice gets it, and an early key does nothing.
  await page.evaluate(()=>document.activeElement.blur());
  offer("early");
  await panel().waitFor();
  assert.equal(await page.evaluate(()=>document.activeElement.dataset.answer),"later");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  assert.equal(await page.evaluate(()=>document.activeElement.dataset.answer),"once");
  await page.keyboard.press("Enter");
  await pause(200);
  assert.ok(await panel().isVisible(),"A key pressed at once answered");
  await answer("never").click();
  await gone();
  assert.equal(hits.length,0);

  // Waits behind an open window.
  await page.press("#line","Alt+o");
  await page.locator("#package-manager[open] #pm-content:not([inert])").waitFor();
  offer("wanted");
  await pause(500);
  assert.ok(!await panel().isVisible());
  await page.click("#pm-close");
  await answer("once").waitFor();
  const loaded = page.waitForEvent("load");
  await answer("once").click();
  await loaded;
  await page.locator("#line:enabled").waitFor();
  assert.deepEqual(hits,["/wanted.xml"]);
  socket.write("Check package\r\n");
  await until(()=>received.includes("package-working"),"The installed package does not work");

  // “Always” over https. This server speaks no TLS, so the download fails.
  offer("Trusted map",{version:"3",description:"Shows a map, your health and who is nearby."},"https");
  await answer("always").waitFor();
  assert.ok(!(await panel().innerText()).includes("not protected"));
  await answer("always").click();
  await gone();
  await stop(page);

  // Remembered after a restart, and the player can change it.
  page = await start();
  offer("early");
  await page.locator("#package-manager-open").waitFor({state:"attached"});
  await pause(700);
  assert.ok(!await panel().isVisible(),"“Never” was forgotten");
  await page.press("#line","Alt+o");
  await page.click("#pm-choices");
  const row = name => page.locator("#pm-results button",{hasText:name});
  await row("early").waitFor();
  assert.equal(await page.locator("#pm-results button").count(),3);
  await row("Trusted map").click();
  const select = page.locator("#pm-info select");
  assert.equal(await select.inputValue(),"always");
  await row("early").click();
  assert.deepEqual(await select.locator("option").evaluateAll(all=>all.map(o=>o.value)),["ask","never"]);
  await select.selectOption("ask");
  await page.waitForFunction(()=>document.getElementById("pm-message").textContent==="Choice saved.");
  if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"choices.png")});
  await page.click("#pm-close");
  offer("early");
  await panel().waitFor();
  await answer("later").click();
  await gone();
  if (process.env.SHOTS) {
    socket.write("\x1b[1mThe Harbour Gate\x1b[0m\r\nGulls wheel over the quay. Exits: north, east.\r\n> ");
    const url = "https://play.example.com/packages/Harbour Panel.mpackage".replace(" ","%20");
    offer("",{version:"2.4",url,description:"Adds a map, health bars and a chat window for Harbour."});
    await answer("always").waitFor();
    await page.screenshot({path:path.join(process.env.SHOTS,"offer.png")});
  }
  await stop(page);

  // Through a proxy the game's own address is unknown, so a download from this
  // network is refused, even though the proxy itself is on it.
  const proxy = http.createServer();
  proxy.on("connect",(_,client)=>{
    const onward = net.connect(game.address().port,"127.0.0.1",()=>{
      client.write("HTTP/1.1 200 OK\r\n\r\n");
      client.pipe(onward).pipe(client);
    });
    for (const end of [client,onward]) end.on("error",()=>{});
  });
  proxy.listen(0,"127.0.0.1");
  await once(proxy,"listening");
  page = await start("--proxy",`http://127.0.0.1:${proxy.address().port}`);
  offer("inside");
  await page.locator("#log",{hasText:"The game offered a package, but"}).waitFor();
  assert.ok(!await panel().isVisible(),"Offered a download from the player's network");
  offer("",{url:"https://play.example.com/outside.zip"});
  await panel().waitFor();
  assert.ok((await panel().innerText()).includes("does not go through your proxy"));
  if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"offer-proxy.png")});

  // One answer turns every offer off for as long as a proxy is used.
  await answer("noproxy").click();
  await gone();
  await page.locator("#log",{hasText:"now ignores packages that games offer while you use a proxy"}).waitFor();
  offer("",{url:"https://play.example.com/another.zip"});
  await pause(700);
  assert.ok(!await panel().isVisible(),"Asked although offers are off");
  await page.press("#line","Alt+o");
  await page.click("#pm-choices");
  await row("Games through a proxy").click();
  const proxied = page.locator("#pm-info select");
  assert.equal(await proxied.inputValue(),"never");
  if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"choices-proxy.png")});
  await proxied.selectOption("ask");
  await page.waitForFunction(()=>document.getElementById("pm-message").textContent==="Choice saved.");
  await page.click("#pm-close");
  offer("",{url:"https://play.example.com/another.zip"});
  await panel().waitFor();
  proxy.close();
  assert.deepEqual(errors,[]);
  await stop(page);
  console.log("ok package offers");
} finally {
  child?.kill();
  await browser.close();
  game.close();
  web.close();
  fs.rmSync(home,{recursive:true,force:true});
}
