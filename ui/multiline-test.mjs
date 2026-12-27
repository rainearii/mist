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
let child, socket;
try {
  let diagnostics="",received="";
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const peer=once(server,"connection");
  child=spawn(binary,["127.0.0.1",String(server.address().port),"--web","--home",home],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk=>diagnostics+=chunk.toString());
  await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostics));
  [socket]=await peer;
  socket.on("data",chunk=>received+=chunk.toString("latin1"));
  for (const fallback of [false,true]) {
  const page=await browser.newPage();
  if (fallback) {
    await page.addInitScript(()=>{
      const supports = CSS.supports.bind(CSS);
      CSS.supports = (...args)=>args[0] !== "field-sizing" && supports(...args);
    });
    await page.route("**/style.css",async route=>{
      const response=await route.fetch();
      await route.fulfill({response,body:(await response.text()).replace("@supports (field-sizing:content)", "@supports (unknown-property:none)")});
    });
  }
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const field=page.locator("#line:enabled");
  const editor=page.locator("#multi-text");
  await field.fill("look");
  async function configureRows(grow) {
    await page.click("#options-menu summary");
    await page.click("#display-open");
    await page.click("#pref-input");
    await page.fill("#display [name=inputRows]","4");
    await page.locator("#display [name=inputGrow]").setChecked(grow);
    await page.click("#display-save");
    await page.waitForSelector("#display",{state:"hidden"});
    await page.waitForSelector(grow ? "textarea#line.grow" : "textarea#line:not(.grow)");
  }
  await configureRows(false);
  assert.equal(await field.inputValue(),"look");
  const height=()=>field.evaluate(el=>el.clientHeight);
  const fixed=await height();
  await configureRows(true);
  const short=await height();
  assert.ok(fixed>short*3);
  const command="say "+"x".repeat(520);
  await field.fill(command);
  assert.equal(await height(),fixed);
  await field.press("Enter");
  await until(()=>received.includes(command+"\r\n"));
  const typed=command.slice(0,4);
  await field.fill(typed);
  assert.equal(await height(),short);
  await field.press("ArrowUp");
  assert.equal(await field.inputValue(),command);
  assert.equal(await height(),fixed);
  await field.press("ArrowDown");
  assert.equal(await field.inputValue(),typed);
  assert.equal(await height(),short);
  if (fallback) {
    assert.equal(await field.evaluate(el=>getComputedStyle(el).fieldSizing),"fixed");
    await field.fill("x".repeat(60));
    const wide=await height();
    await page.setViewportSize({width:490,height:720});
    await page.waitForFunction(h=>document.querySelector("#line").clientHeight>h,wide);
    await page.setViewportSize({width:1280,height:720});
    await page.waitForFunction(h=>document.querySelector("#line").clientHeight===h,wide);
    await configureRows(false);
    assert.equal(await height(),fixed);
    await page.close();
    break;
  }
  await field.fill("look");
  await field.press("Shift+Enter");
  await editor.waitFor();
  assert.equal(await editor.inputValue(),"look\n");
  await editor.press("Escape");
  assert.equal(await field.inputValue(),"look");
  await field.evaluate(input=>{
    input.setSelectionRange(4,4);
    const clipboardData = new DataTransfer();
    clipboardData.setData("text/plain","\r\nscore\r\n\r\n");
    input.dispatchEvent(new ClipboardEvent("paste",{clipboardData,cancelable:true}));
  });
  await editor.waitFor();
  assert.equal(await editor.inputValue(),"look\nscore\n\n");
  await editor.press("Enter");
  assert.ok(!received.includes("look"));
  await editor.press("Control+Enter");
  await until(()=>received.includes("look\r\nscore\r\n"));
  await editor.waitFor({state:"hidden"});
  await field.press("ArrowUp");
  assert.equal(await field.inputValue(),"score");
  await page.click("#options-menu summary");
  await page.click("#multi-open");
  await editor.fill("ü".repeat(4097));
  assert.ok(await page.isDisabled("#multi-send"));
  await editor.fill("line\n".repeat(101));
  assert.ok(await page.isDisabled("#multi-send"));
  await editor.fill("draft\nunsent");
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#line[type=password]");
  assert.ok(await editor.isHidden());
  assert.equal(await editor.inputValue(),"");
  assert.ok(await page.isDisabled("#multi-open"));
  await field.fill("private");
  await field.press("Shift+Enter");
  assert.ok(await editor.isHidden());
  assert.equal(await field.inputValue(),"private");
  assert.doesNotMatch(received,/draft|unsent|private|score\r\n\r\n/);
  socket.write(Buffer.from([255,252,1]));
  await page.waitForSelector("textarea#line.grow");
  assert.equal(await field.inputValue(),"");
  await page.close();
  received="";
  }
  console.log("Command wrapping, fixed and growing rows, multiline paste, draft cancel, ordered delivery, recall, limits and password guard passed");
}finally{
  socket?.destroy();
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true,force:true});
}
