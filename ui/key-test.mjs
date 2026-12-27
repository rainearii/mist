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
  const script = path.join(home, "keys.lua");
  fs.writeFileSync(script,`
    local shift=mudlet.keymodifier.Shift
    assert(permGroup("nav","key"))
    permKey("look","nav",shift,mudlet.key.F2,"assert(holdingModifiers(mudlet.keymodifier.Shift)) send('look',false)")
    permKey("profileMap","nav",mudlet.keymodifier.Alt,mudlet.key.M,"send('profileMap',false)")
    tempKey(mudlet.key.F8,function() return mistInsertText("added") end)
    tempKey(mudlet.key.A,function() send("attack",false) end)
    tempKey(mudlet.key.Up,function() send("up",false) end)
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
  const errors=[], shortcuts=[];
  page.on("request", request => {
    if (request.url().endsWith("/input") && request.postDataJSON()?.type === "key") shortcuts.push(request);
  });
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  const field=page.locator("#line");
  await field.fill("draft");
  await field.press("b");
  await field.press("Shift+KeyA");
  assert.equal(await field.inputValue(),"draftbA");
  await field.press("a");
  await until(() => received.includes("attack\r\n"));
  await field.press("Shift+F2");
  await until(() => received.includes("look\r\n"));
  await field.press("ArrowUp");
  await until(() => received.includes("up\r\n"));
  assert.equal(await field.inputValue(),"draftbA");
  const sideHidden = await page.isHidden("#side");
  await field.press("Alt+m");
  await until(()=>received.includes("profileMap\r\n"));
  assert.equal(await page.isHidden("#side"),sideHidden);
  // Hold the actual key reply until after a newer edit or password prompt.
  let release;
  await page.route("**/input",async route=>{
    const data=route.request().postDataJSON();
    if(data.type!=="key" || data.code!==0x01000037) return route.continue();
    assert.deepEqual(Object.keys(data).sort(),["code","id","modifiers","type"]);
    const response=await route.fetch();
    assert.equal(await response.json(),"added");
    release=()=>route.fulfill({response});
  });
  await field.press("F8");
  await until(()=>release);
  await field.fill("new draft");
  await release();
  release=null;
  await pause(100);
  assert.equal(await field.inputValue(),"new draft");
  await field.press("F8");
  await until(()=>release);
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#line[type=password]");
  await field.press("a");
  await release();
  await field.press("F8");
  await pause(100);
  assert.equal(await field.inputValue(),"a");
  await field.press("Alt+m");
  assert.equal(await page.isHidden("#side"),sideHidden);
  assert.equal(shortcuts.length,6);
  // Replay a valid request from the old frame to test the host-side guard.
  const stale = shortcuts[0];
  const replay = await page.request.post(stale.url(), {
    headers: {authorization: (await stale.allHeaders()).authorization}, data: stale.postDataJSON(),
  });
  assert.ok(replay.ok());
  await pause(200);
  assert.equal(received.split("attack\r\n").length,2);
  assert.deepEqual(errors,[]);
  console.log("Key matching, draft history and secret input checks passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
