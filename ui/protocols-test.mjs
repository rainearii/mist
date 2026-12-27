// Check the saved choices on the wire, including restoration of defaults.
import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";
import assert from "node:assert/strict";
import { quit } from "./quit.mjs";

const client = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
const browser = await chromium.launch({executablePath:process.env.CHROMIUM,headless:true});
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mud-protocols-"));
const server = net.createServer();
async function until(test) {
  for (let i=0;i<200;i++) {
    if (test()) return;
    await pause(50);
  }
  throw Error("Timed out waiting for client");
}
let child, socket;
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  for (const round of [1,2,3]) {
    let diagnostics = "", wire = Buffer.alloc(0);
    const peer = once(server,"connection");
    child = spawn(client,["127.0.0.1",String(server.address().port),"--home",home,"--web"],
      {stdio:["ignore","ignore","pipe"]});
    child.stderr.on("data",chunk=>diagnostics+=chunk);
    await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostics));
    [socket] = await peer;
    socket.on("data",chunk=>wire=Buffer.concat([wire,chunk]));
    const page = await browser.newPage();
    page.setDefaultTimeout(8000);
    await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
    await page.click("#options-menu summary");
    await page.locator("#display-open").click();
    await page.click("#pref-main");
    const width = page.locator('select[name="width"]');
    assert.equal(await width.inputValue(),round===1?"auto":"wide");
    if (round===1) await width.selectOption("wide");
    await page.click("#pref-connection");
    await page.click("#protocol-options summary");
    const reader = page.locator('select[name="Screen reader"]');
    assert.equal(await reader.inputValue(),round===2?"yes":"");
    if (round===1) await reader.selectOption("yes");
    const gmcp = page.locator('select[name="GMCP"]');
    const msdp = page.locator('select[name="MSDP"]');
    assert.equal(await gmcp.inputValue(),round===2?"no":"");
    assert.equal(await msdp.inputValue(),round===2?"yes":"");
    const mccp = page.locator('select[name="MCCP"]');
    assert.equal(await mccp.inputValue(),round===2?"no":"");
    assert.ok((await page.locator("#protocol-rows label",{has:mccp}).innerText()).includes("Turn it off"));
    if (round!==3) {
      if (round===1) {
        await gmcp.selectOption("no");
        await msdp.selectOption("yes");
        await mccp.selectOption("no");
      } else {
        await page.locator("#protocol-defaults").click();
      }
      await page.locator("#protocol-save").click();
      await page.waitForFunction(()=>document.querySelector("#protocol-status").textContent.startsWith("Saved"));
      assert.deepEqual(JSON.parse(fs.readFileSync(path.join(home,"telnet-options.json"))),
        round===1?{GMCP:false,MCCP:false,MSDP:true,"Screen reader":true}:{});
    }
    if (round===1) {
      assert.ok(!fs.existsSync(path.join(home,"display.json")));
      await page.locator("#display-save").click();
      await page.locator("#display").waitFor({state:"hidden"});
    }
    // Server WILL GMCP / WILL MSDP after saving. Only the prior launch's edits apply.
    socket.write(Buffer.from([255,251,201,255,251,69,255,251,86]));
    const response = (code,allowed)=>wire.includes(Buffer.from([255,allowed?253:254,code]));
    await until(()=>response(201,round!==2) && response(69,round===2) && response(86,round!==2));
    socket.write(Buffer.from([255,253,24,...Array(3).fill([255,250,24,1,255,240]).flat()]));
    await until(()=>wire.includes(Buffer.from("MTTS ")));
    assert.ok(wire.includes(Buffer.from(round===2?"MTTS 2381":"MTTS 2317")));
    const exit = once(child,"exit");
    await quit(diagnostics);
    await exit;
    await page.close();
    child = null;
  }
  console.log("Protocol settings, negotiation, character width and restoring defaults passed");
} finally {
  socket?.destroy();
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
