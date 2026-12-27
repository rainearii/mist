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
  const script = path.join(home, "actions.lua");
  fs.writeFileSync(script,`
    local look=assert(addCommand{name="Look",tooltip="Survey",shortcut="Ctrl+F3",menuPath="Explore"})
    local multi=assert(addCommand{name="Multi",surfaces="menu",shortcut="Ctrl+F8, Ctrl+F9"})
    local stop=assert(addCommand{name="Stop",surfaces="toolbar"})
    assert(setCommandChecked(look,false))
    assert(setCommandPulse(look,true))
    assert(disableCommand(stop))
    registerAnonymousEventHandler("sysCommandClicked",function(_,id)
      if id==look then
        send("look",false)
        enableCommand(stop)
      elseif id==multi then send("multi",false)
      elseif id==stop then
        removeCommand(look)
      end
    end)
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
  await page.waitForSelector("#line:enabled");
  const look=page.locator("#addon-buttons button[title=Survey]");
  const stop=page.locator("#addon-buttons button",{hasText:"Stop"});
  assert.ok(await stop.isDisabled());
  assert.ok(await look.evaluate(node => node.classList.contains("pulsing")));
  await look.click();
  await until(() => received.includes("look\r\n"));
  await page.waitForSelector('#addon-buttons button[aria-pressed="true"]');
  await page.locator("#extensions > summary").click();
  await page.locator("#addon-menu summary").click();
  await page.locator("#addon-menu button",{hasText:"Look"}).click();
  await until(() => received.split("look\r\n").length===3);
  await page.locator("#line").press("Control+F3");
  await until(() => received.split("look\r\n").length===4);
  await page.locator("#line").press("Control+F8");
  assert.ok(!received.includes("multi"));
  await page.locator("#line").press("Control+F9");
  await until(()=>received.includes("multi\r\n"));
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#line[type=password]");
  assert.ok(await stop.isDisabled());
  socket.write(Buffer.from([255,252,1]));
  await stop.click();
  await look.waitFor({state:"detached"});
  assert.deepEqual(errors,[]);
  console.log("Toolbar, menu, toggle, shortcut and password guards passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
