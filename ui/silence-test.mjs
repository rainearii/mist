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
  const script = path.join(home, "silence.lua");
  fs.writeFileSync(script,`
    tempTrigger("buzz",function() silenceText("buzz") end)
    tempExactMatchTrigger("noise",function()
      silenceLine()
      announce("Low health","importantall")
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
  socket.write("buzzhello buzzworld\r\nnoise\r\n");
  await until(async()=> (await page.locator("#log").textContent()).includes("noise"));
  assert.match(await page.locator("#log").textContent(),/buzzhello buzzworld/);
  assert.equal(await page.locator("#log").getAttribute("aria-live"),"off");
  assert.equal(await page.locator("#announcements").textContent(),"hello world");
  assert.equal(await page.locator("#urgent-announcements").textContent(),"Low health");
  assert.deepEqual(errors,[]);
  console.log("Visible log and filtered live announcements passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
