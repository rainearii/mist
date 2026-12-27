// Safe start: nothing of the player's runs, everything can be repaired, and the
// next start is normal. SHOTS=folder keeps a screenshot.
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
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-safe-"));
const profile = path.join(home,"profile"), rules = path.join(profile,"mist-automation.json");
const say = word => `send("ran-${word}", false)`;
// Sent once the profile is ready.
const later = word => `tempTimer(0.1, function() ${say(word)} end)`;
fs.writeFileSync(path.join(home,"make.lua"),`
  if exists("Watch","trigger") > 0 then return end
  permSubstringTrigger("Watch","",{"Check rules"},[[${say("trigger")}]])
  permAlias("Go","","^go$",[[${say("alias")}]])
  permTimer("Beat","",0.2,[[${say("timer")}]]) enableTimer("Beat")
  permKey("Strike","",0,0x01000031,[[${say("key")}]])
  permScript("Boot","",[[${later("script")}]]) enableScript("Boot")
`);
fs.writeFileSync(path.join(home,"startup.lua"),later("startup"));
const xml = `<MudletPackage version="1.001"><ScriptPackage><Script isActive="yes" isFolder="no"><name>boot</name>
<script>${later("package")}</script></Script></ScriptPackage></MudletPackage>`;
const hits = [];
const web = http.createServer((request,response)=>{ hits.push(request.url); response.end(xml); });
const game = net.createServer();
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
let child, socket, diagnostic = "", received = "";
const errors = [];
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
  child = spawn(binary,["127.0.0.1",String(game.address().port),"--web","--no-browser","--home",profile,...extra],
    {env,stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk=>diagnostic+=chunk);
  await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostic),"No console");
  [socket] = await peer;
  socket.on("error",()=>{});
  socket.on("data",chunk=>received+=chunk.toString("latin1"));
  socket.write(Buffer.from([255,251,201]));
  const page = await browser.newPage({viewport:{width:1100,height:760},colorScheme:"dark"});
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
const command = async (page,text) => { await page.fill("#line",text); await page.press("#line","Enter"); };
const ran = word => received.includes(`ran-${word}\r\n`);
const packages = () => JSON.parse(fs.readFileSync(path.join(profile,".mist-packages/manifest.json"),"utf8"));
async function install(page,file) {
  await page.click("#tools-menu summary");
  await page.click("#package-manager-open");
  // The page ignores a chosen file while it is still loading the list.
  await page.locator("#package-manager[open] #pm-content:not([inert])").waitFor();
  await page.locator("#pm-file").setInputFiles({name:file,mimeType:"text/xml",buffer:Buffer.from(xml)});
  await page.check("#pm-trust");
  const warning = await page.innerText("#pm-warning");
  const loaded = page.waitForEvent("load");
  await page.click("#pm-install");
  await loaded;
  await page.waitForSelector("#pm-results button");
  await page.click("#pm-close");
  return warning;
}
try {
  web.listen(0,"127.0.0.1");
  game.listen(0,"127.0.0.1");
  await Promise.all([once(web,"listening"),once(game,"listening")]);

  // A normal start with one of everything.
  // The option saves the rules that the script makes.
  let page = await start("--script",path.join(home,"make.lua"),"--automation",rules);
  assert.ok(await page.isHidden("#safe-start"));
  await until(()=>ran("timer"),"The rules were not made");
  assert.match(await install(page,"Helper.xml"),/runs its startup scripts/);
  await until(()=>ran("package") && ran("script"),"The package and script did not run");
  await stop(page);
  const before = fs.readFileSync(rules,"utf8"), pins = packages();
  assert.equal(pins.entries.length,1);

  // The same game in safe start: only what the player types is sent.
  page = await start("--safe-start","--script",path.join(home,"startup.lua"));
  assert.match(await page.innerText("#safe-start"),/^Safe start: your scripts, triggers, .* are not running/);
  await page.locator("#log",{hasText:"Safe start: none of your scripts"}).waitFor();
  // There is nothing to stop or to resume.
  assert.ok(await page.isDisabled("#foot-stop"));
  assert.equal(await page.getAttribute("#foot-stop","aria-pressed"),"false");
  socket.write("Check rules\r\n");
  const text = JSON.stringify({version:"1",url:`http://127.0.0.1:${web.address().port}/Offer.xml`});
  socket.write(Buffer.concat([Buffer.from([255,250,201]),Buffer.from("Client.GUI "+text),Buffer.from([255,240])]));
  socket.write("After the offer\r\n");
  await page.locator("#log",{hasText:"After the offer"}).waitFor();
  await page.press("#line","F2");
  await command(page,"go");
  await until(()=>received.includes("go\r\n"),"The typed command was not sent");
  // Nor can a page that still shows the button resume them.
  assert.ok(await page.evaluate(()=>current.automationPaused),"The page would still offer keys and buttons");
  await page.evaluate(async ()=>{
    for (const paused of [true,false]) await post({type:"pauseautomation",generation:current.profileGeneration,paused});
  });
  await pause(700);
  assert.ok(!received.includes("ran-"),received);
  assert.ok(!await page.locator("#package-offer:popover-open").count(),"The game's offer was shown");
  assert.deepEqual(hits,[]);
  assert.equal(fs.readFileSync(rules,"utf8"),before);
  if (process.env.SHOTS) await page.screenshot({path:`${process.env.SHOTS}/safe-start.png`});

  // Every item is there. Switch the script off and save.
  await page.click("#tools-menu summary");
  await page.click("#automation-scripts");
  await page.locator("#ae-tree").getByText("Boot").click();
  await page.locator("#automation-editor").getByLabel("Enabled",{exact:true}).uncheck();
  await page.locator("#ae-source").press("Control+s");
  await page.waitForSelector("#ae-close:enabled");
  await until(()=>fs.readFileSync(rules,"utf8")!==before,"The change was not saved");
  const expected = JSON.parse(before);
  expected.scripts.find(item=>item.name==="Boot").enabled = false;
  assert.deepEqual(JSON.parse(fs.readFileSync(rules,"utf8")),expected);
  await page.click("#ae-close");
  await page.waitForSelector("#automation-editor",{state:"detached"});

  // Packages are listed. A change reloads the profile, still in safe start.
  await page.click("#tools-menu summary");
  await page.click("#package-manager-open");
  await page.locator("#pm-results button",{hasText:"Helper"}).click();
  await page.click("#pm-remove");
  assert.match(await page.innerText("#pm-warning"),/Nothing in it runs until you open the game without safe start/);
  if (process.env.SHOTS) await page.screenshot({path:`${process.env.SHOTS}/safe-start-packages.png`});
  const loaded = page.waitForEvent("load");
  await page.click("#pm-confirm");
  await loaded;
  await page.locator("#pm-results button",{hasText:"Disabled"}).waitFor();
  await page.click("#pm-close");
  assert.ok(await page.isVisible("#safe-start"));
  socket.write("Check rules\r\nAfter the change\r\n");
  await page.locator("#log",{hasText:"After the change"}).waitFor();
  await pause(500);
  assert.ok(!received.includes("ran-"),received);
  assert.deepEqual(packages().entries.map(pin=>[pin.sha256,pin.enabled]),[[pins.entries[0].sha256,false]]);
  await stop(page);
  assert.deepEqual(JSON.parse(fs.readFileSync(rules,"utf8")),expected);

  // The next start is a normal one, without the two items switched off.
  page = await start("--script",path.join(home,"startup.lua"));
  assert.ok(await page.isHidden("#safe-start"));
  socket.write("Check rules\r\n");
  await command(page,"go");
  await until(()=>ran("trigger") && ran("alias") && ran("timer") && ran("startup"),"The rules do not run again");
  assert.ok(!ran("script") && !ran("package"),received);
  await stop(page);
  assert.deepEqual(errors,[]);
  console.log("Safe start: checks passed");
} finally {
  await browser.close();
  socket?.destroy();
  if (child?.exitCode === null) child.kill("SIGKILL");
  game.close();
  web.close();
  fs.rmSync(home,{recursive:true,force:true});
}
