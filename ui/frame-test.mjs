// Exercise MXP frame routing and ownership through the loopback web console.
import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mist-frames-"));
const server = net.createServer();
let child, socket;
try {
  const file = path.join(home, "frames.lua");
  fs.writeFileSync(file, `
    assert(setConfig("specialForceMXPProcessorOn",true))
    createMiniConsole("scriptOwned",0,0,200,80)
    echo("scriptOwned","profile text")
  `);
  server.on("connection", peer => {
    socket = peer;
    peer.on("error", () => {});
    peer.resume();
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  child = spawn(binary, ["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home,"--script",file],
    {env:{...process.env,HOME:home},stdio:["ignore","ignore","pipe"]});
  let url, diagnostics="";
  child.stderr.on("data", bytes => {
    if (!url) {
      diagnostics += bytes;
      url = diagnostics.match(/Console: (\S+#[0-9a-f]{64})/)?.[1];
    }
  });
  for (let i=0; i<200 && !(socket && url) && child.exitCode===null; i++) await pause(50);
  assert.ok(socket && url,"Loopback console did not start");
  const errors=[];
  const page=await browser.newPage({viewport:{width:1180,height:760}});
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(url);
  const mini = name => page.locator('.widget.miniconsole[data-name="'+name+'"]');
  const log = page.locator("#log");
  await mini("scriptOwned").waitFor();
  await page.locator("#line").focus();
  socket.write('<FRAME Name="scriptOwned"><FRAME scriptOwned ACTION=close>owner check\n');
  socket.write('<FRAME Name="box" EXTERNAL WIDTH=300 HEIGHT=180 SCROLLING=no TITLE="<img src=x>">\n');
  socket.write('<DEST box>routed text</DEST>main remains\n');
  await page.waitForFunction(() => document.querySelector("#log").textContent.includes("main remains"));
  const box = mini("box");
  await box.waitFor();
  assert.match(await mini("scriptOwned").textContent(),/profile text/);
  assert.match(await box.textContent(),/routed text/);
  assert.doesNotMatch(await log.textContent(),/routed text/);
  assert.equal(await box.locator("img").count(),0);
  assert.equal(await box.getAttribute("title"),"<img src=x>");
  assert.deepEqual(await box.evaluate(el => [el.style.width,el.style.height]),["300px","180px"]);
  assert.equal(await box.evaluate(el => getComputedStyle(el).overflowY),"hidden");
  assert.equal(await page.evaluate(() => document.activeElement.id),"line");
  assert.equal(page.context().pages().length,1);
  socket.write("<DEST box EOF>new content</DEST>after erase\n");
  await page.waitForFunction(() => document.querySelector("#log").textContent.includes("after erase"));
  assert.match(await box.textContent(),/new content/);
  assert.doesNotMatch(await box.textContent(),/routed text/);
  socket.write("<FRAME box ACTION=close>close complete\n");
  await box.waitFor({state:"detached"});
  assert.deepEqual(errors,[]);
  console.log("Frame ownership, routing, text-only title, scroll mode, focus, EOF and close passed");
} finally {
  socket?.destroy();
  if (child?.exitCode===null && child.signalCode===null) {
    const done=once(child,"exit");
    child.kill();
    await done;
  }
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true,force:true});
}
