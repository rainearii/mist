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
  const script = path.join(home, "attention.lua");
  fs.writeFileSync(script,`
    tempExactMatchTrigger("focus?", function()
      send("focus="..tostring(hasFocus()),false)
    end)
    tempExactMatchTrigger("ping",function()
      alert()
      assert(showNotification("Message", "<img src=x>",60))
      assert(showNotification("Temporary","Expires",0.3))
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
  async function checkFocus(expected) {
    await until(async () => {
      socket.write("focus?\r\n");
      await pause(80);
      return received.includes("focus="+expected);
    });
    received="";
  }
  await checkFocus(true);
  // Headless pages can all appear focused. Simulate the browser focus signal.
  await page.evaluate(() => {
    document.hasFocus=()=>false;
    window.dispatchEvent(new Event("blur"));
  });
  await checkFocus(false);
  socket.write("ordinary output\r\n");
  await page.waitForFunction(() => document.title.startsWith("●"));
  await page.evaluate(() => {
    delete document.hasFocus;
    window.dispatchEvent(new Event("focus"));
  });
  await checkFocus(true);
  await page.click("#options-menu summary");
  await page.click("#display-open");
  await page.click("#pref-general");
  await page.uncheck("[name=activity]");
  await page.click("#display-apply");
  await page.waitForSelector("#display",{state:"hidden"});
  await page.evaluate(() => {
    document.hasFocus=()=>false;
    window.dispatchEvent(new Event("blur"));
  });
  await checkFocus(false);
  socket.write("quiet output\r\n");
  await until(async()=> (await page.locator("#log").textContent()).includes("quiet output"));
  assert.equal(await page.title(),"M*st");
  socket.write("ping\r\n");
  const stack=page.locator("#notifications");
  await page.waitForFunction(() => document.title.startsWith("●"));
  assert.equal(await stack.locator("img").count(),0);
  assert.match(await stack.textContent(),/<img src=x>/);
  assert.match(await stack.textContent(),/Expires/);
  await page.evaluate(() => {
    delete document.hasFocus;
    window.dispatchEvent(new Event("focus"));
  });
  await checkFocus(true);
  assert.equal(await page.title(),"M*st");
  await until(async () => !(await stack.textContent()).includes("Expires"));
  await stack.getByRole("button").click();
  await until(async () => !(await stack.textContent()));
  socket.write("more\r\n");
  await until(async()=> (await page.locator("#log").textContent()).includes("more"));
  assert.equal(await stack.textContent(),"");
  assert.deepEqual(errors,[]);
  console.log("Focus changes, tab alert, text-only notifications, expiry and dismissal passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
