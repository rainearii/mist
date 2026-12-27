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
  const script = path.join(home, "sharing.lua");
  fs.writeFileSync(script,`
    assert(getClipboardText()=="")
    assert(not openUrl("javascript:alert(1)"))
    assert(not openWebPage("file:///etc/passwd"))
    assert(not openUrl("https://user@host.invalid"))
    tempExactMatchTrigger("offer",function()
      assert(setClipboardText("<b>Ship</b> 🌊"))
      assert(openWebPage("https://example.invalid/docs?q=船"))
    end)
    tempExactMatchTrigger("replace",function()
      assert(openUrl("https://other.invalid/new"))
    end)
    tempExactMatchTrigger("invite",function()
      assert(setDiscordGameUrl("https://discord.gg/sample","<i>Game</i>"))
    end)
    tempExactMatchTrigger("inspect",function()
      local text=getClipboardText()
      if text=="wharf\\n🌊" then send("read",false)
      elseif text=="" then send("empty",false)
      else send("script",false) end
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
  // Never navigate to a real website or touch the desktop clipboard in a test.
  await page.addInitScript(()=>{
    window.ops=[];
    Object.defineProperty(navigator,"clipboard",{value:{
      writeText:async text=>window.ops.push(["copy",text]),
      readText:async ()=>window.ops.push(["unexpected read"])
    }});
    window.open=(...args)=>window.ops.push(["open",...args]);
  });
  const url=diagnostics.match(/Console: (\S+)/)[1];
  await page.goto(url);
  await page.waitForSelector("#line:enabled");
  const share=page.locator("#share"), dialog=page.locator("#sharing");
  const button=id=>page.locator("#share-"+id).click();
  const inspect=async expected=>{
    received="";
    await until(async()=>{
      socket.write("inspect\r\n");
      await pause(65);
      return received.includes(expected+"\r\n");
    });
  };
  await inspect("empty");
  socket.write("offer\r\n");
  await page.waitForSelector("#share.pending",{state:"attached"});
  await inspect("script");
  assert.ok(!await dialog.isVisible());
  assert.deepEqual(await page.evaluate(()=>window.ops),[]);
  await page.click("#log-menu summary");
  await share.click();
  assert.equal(await page.locator("#share-origin").innerText(),"https://example.invalid");
  assert.equal(await page.locator("#share-out").inputValue(),"<b>Ship</b> 🌊");
  assert.equal(await dialog.locator("b:not(#share-origin)").count(),0);
  await button("copy");
  await button("open");
  assert.deepEqual(await page.evaluate(()=>window.ops),[
    ["copy","<b>Ship</b> 🌊"],
    ["open","https://example.invalid/docs?q=%E8%88%B9","_blank","noopener,noreferrer"],
  ]);
  socket.write("replace\r\n");
  await dialog.waitFor({state:"hidden"});
  await page.click("#log-menu summary");
  await share.click();
  assert.equal(await page.locator("#share-origin").innerText(),"https://other.invalid");
  await button("dismiss");
  await page.waitForFunction(()=>!document.querySelector("#share.pending"));
  await page.click("#log-menu summary");
  await share.click();
  assert.ok(!await page.locator("#share-link").isVisible());
  const edit=page.locator("#share-in");
  await edit.fill("wharf\n🌊");
  await inspect("script");
  // Wait for the viewer to receive the new revision before reopening.
  const imported = page.waitForResponse(async response => response.url().endsWith("/state")
    && response.ok() && (await response.json()).sharing?.revision === 2);
  await button("import");
  await imported;
  await inspect("read");
  const state=await page.request.get(url.split("#")[0]+"state",{headers:{Authorization:"Bearer "+url.split("#")[1]}});
  assert.ok(state.ok() && !(await state.text()).includes("wharf"));
  await page.click("#log-menu summary");
  await share.click();
  await button("clear");
  await inspect("empty");
  socket.write("invite\r\n");
  await page.waitForSelector("#share.pending",{state:"attached"});
  await page.click("#log-menu summary");
  await share.click();
  assert.equal(await page.locator("#share-game").innerText(),"<i>Game</i>");
  assert.equal(await page.locator("#share-invite-address").inputValue(),"https://discord.gg/sample");
  assert.equal((await page.evaluate(()=>window.ops)).length,2);
  await button("open-invite");
  assert.deepEqual(await page.evaluate(()=>window.ops[2]),["open","https://discord.gg/sample","_blank","noopener,noreferrer"]);
  socket.write(Buffer.from([255,251,1]));
  await dialog.waitFor({state:"hidden"});
  assert.ok(await share.isDisabled());
  assert.equal((await page.evaluate(()=>window.ops)).length,3);
  assert.deepEqual(errors,[]);
  console.log("Explicit clipboard exchange, private imports, confirmed links and hidden-input checks passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
