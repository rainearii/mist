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
const root = fs.mkdtempSync(path.join(os.tmpdir(),"mist-games-"));
const profiles = path.join(root,"profiles");
const home = path.join(profiles,"Sailor");
for (const name of ["Sailor","Pinned","Smith"]) fs.mkdirSync(path.join(profiles,name),{recursive:true});
fs.writeFileSync(path.join(root,"connections.json"),'[{"name":"Pinned","map":"coast.dat"}]');
const script = path.join(root,"mapped.lua");
fs.writeFileSync(script,'addRoom(1,addAreaName("Docks")); setRoomName(1,"Pier"); centerview(1)');
const server = net.createServer(s => { s.on("error",()=>{}); s.resume(); });
const running = [];
const start = async (folder,extra=[]) => {
  const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
  const child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser",
    "--profile",path.basename(folder),"--home",folder,...extra],{stdio:["ignore","ignore","pipe"]});
  running.push(child);
  let text = "";
  child.stderr.on("data",chunk => text += chunk);
  for (let i=0; i<400 && !text.includes("Console: "); i++) await pause(50);
  const page = await browser.newPage({viewport:{width:1050,height:800}});
  page.setDefaultTimeout(7000);
  await page.goto(text.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  return page;
};
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const page = await start(home,["--script",script]);
  await page.waitForFunction(() => current?.map?.rooms.some(room => room.current));
  await page.evaluate(() => openTools());
  await page.getByText("Copy map to other games").click();
  await page.waitForSelector("#games-list label");
  assert.deepEqual(await page.locator("#games-list label").allInnerTexts(),
    ["Pinned (starts with its own Map file setting)","Smith"]);
  assert.ok(await page.locator("#games-list input").first().isDisabled());
  await page.click("#games-save");
  await page.getByText("Choose at least one game.").waitFor();
  await page.getByLabel("Smith").check();
  await page.click("#games-save");
  await page.getByText("Copied to Smith.").waitFor();
  if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"map-games.png")});
  assert.equal(fs.readdirSync(path.join(profiles,"Smith","map")).length,1);
  assert.ok(!fs.existsSync(path.join(profiles,"Pinned","map")));

  // The other game opens with the copied map.
  const follow = path.join(root,"follow.lua");
  fs.writeFileSync(follow,"tempTimer(0.1,[[centerview(1)]])");
  const smith = await start(path.join(profiles,"Smith"),["--script",follow]);
  await smith.waitForFunction(() => current?.map?.rooms.some(room => room.name==="Pier"));
  console.log("Map to other games: PASS");
} finally {
  for (const child of running) child.kill();
  server.close();
  await browser.close();
  fs.rmSync(root,{recursive:true,force:true});
}
