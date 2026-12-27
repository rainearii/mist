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
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  let diagnostics="",received="";
  const peer = once(server,"connection");
  child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk=>diagnostics+=chunk.toString());
  await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostics));
  [socket] = await peer;
  socket.on("data",chunk=>received+=chunk.toString("latin1"));
  const page = await browser.newPage({viewport:{width:850,height:640}});
  const errors = [];
  page.on("pageerror",e=>errors.push(e.message));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const field = page.locator("#line:enabled");
  const search = page.locator("#palette-query");
  const current = page.locator("#palette-results [aria-selected=true]");
  await field.fill("north then east");
  await field.evaluate(e=>e.setSelectionRange(3,8));
  await field.press("Control+k");
  const status = page.locator("#palette-count");
  for (const [expression,result] of [["=12*4",48],["= 2+3 * 4",14],["=-(2 + .5)/2",-1.25],["=9-4-5",0]]) {
    await search.fill(expression);
    assert.equal(await status.textContent(),"Result: "+result);
    assert.ok(await page.isDisabled("#palette-pin"));
    assert.equal(await current.count(),0);
    await search.press("Enter");
    assert.equal(await search.inputValue(),expression);
  }
  for (const invalid of ["=1/0","=0/0","=12 34","=1+", "=(1+2", "=2)","=2**3","=1e3",
    '=send("never execute")',"="+"(".repeat(17)+"1"+")".repeat(17)]) {
    await search.fill(invalid);
    assert.equal(await status.textContent(),"Invalid calculation");
  }
  await search.press("Escape");
  assert.equal(await search.inputValue(),"");
  assert.ok(!received.includes("12*4"));
  await search.fill("3d preview");
  assert.match(await current.textContent(), /3D previewPreferences › Mapper/);
  await search.press("Escape");
  assert.equal(await search.inputValue(),"");
  await search.press("Escape");
  assert.deepEqual(await field.evaluate(e=>[e===document.activeElement,e.value,e.selectionStart,e.selectionEnd]),
    [true,"north then east",3,8]);

  // Disconnect is the first menu entry, but Enter must not choose it unasked.
  const rows = page.locator("#palette-results [role=option]");
  const quit = rows.filter({has:page.locator("span",{hasText:/^(★ )?Disconnect$/})});
  const unasked = async () => {
    assert.equal(await current.count(),1);
    assert.doesNotMatch(await current.textContent(),/Disconnect/);
  };
  await field.press("Control+k");
  await unasked();
  assert.doesNotMatch(await rows.first().textContent(),/Disconnect/);
  await search.fill(">");
  await unasked();
  // Asked for, it is the selected match. Used recently or pinned, it is still not preselected.
  await search.fill("disconnect");
  assert.match(await current.textContent(),/^Disconnect/);
  await page.evaluate(()=>document.getElementById("quit").addEventListener("click",e=>e.stopImmediatePropagation(),{once:true,capture:true}));
  await search.press("Enter");
  await field.press("Control+k");
  assert.match(await quit.textContent(),/Recent/);
  await unasked();
  await search.fill("disconnect");
  await search.press("Control+k");
  await search.fill("");
  assert.match(await rows.first().textContent(),/★ Disconnect/);
  await unasked();
  await search.fill("*");
  assert.equal(await current.count(),0);
  await search.press("Enter");
  assert.ok(await search.isVisible());
  await search.press("ArrowDown");
  assert.match(await current.textContent(),/★ Disconnect/);
  await search.press("Control+k");
  await search.press("Escape");
  await search.press("Escape");

  await page.click("#tools-menu summary");
  await page.click("#palette-open");
  await search.fill("3d preview");
  await search.press("Control+k");
  assert.equal(await page.textContent("#palette-pin"),"Unpin");
  await search.press("Enter");
  await page.waitForSelector("#settings-map input[name=perspective]:focus");
  await page.keyboard.press("Control+k");
  assert.ok(await search.isHidden());
  await page.click("#display-close");
  await field.press("Control+k");
  assert.match(await current.textContent(),/★ 3D preview/);
  await search.press("ArrowDown");
  assert.doesNotMatch(await current.textContent(),/★ 3D preview/);
  await search.fill("first commands");
  await search.press("Enter");
  await page.waitForSelector("#game-help h3:focus");
  await page.keyboard.press("Escape");
  await field.press("Control+k");
  // Pinned results stay ahead of recent choices. A shortcut can select
  // its exact menu action even when a pinned setting opens the same dialog.
  assert.match(await current.textContent(),/★ 3D preview.*Recent/);
  await search.press("ArrowDown");
  assert.match(await current.textContent(),/First commandsHelp · Recent/);
  for (const [shortcut,label] of [["alt+p","Preferences"],["ctrl+f","Find in console"],["ctrl+r","History"]]) {
    await search.fill(shortcut);
    assert.ok((await current.locator("span").textContent()).endsWith(label));
  }
  await search.fill("mute all media");
  await page.evaluate(()=>document.getElementById("mute").disabled=true);
  await search.press("Enter");
  assert.equal(await page.getAttribute("#mute","aria-pressed"),"false");
  await search.fill("");
  assert.equal(await page.locator("#palette-results small").filter({hasText:"· Recent"}).count(),3);
  // Navigate by an option label without changing the setting.
  await search.fill("courier new");
  assert.match(await current.textContent(),/Font familyPreferences › Appearance/);
  await search.press("Enter");
  await page.waitForSelector("select[name=family]:focus");
  assert.equal(await page.inputValue("select[name=family]"),"default");
  await page.click("#display-close");
  await field.press("Control+k");
  await search.fill("search programming fonts");
  await search.press("Enter");
  await page.waitForSelector("#font-search:focus");
  await page.fill("#font-search","privatefontquery");
  await page.click("#display-close");
  await field.press("Control+k");
  await search.fill("privatefontquery");
  assert.equal(await page.textContent("#palette-count"),"No matching actions");
  await search.fill('send("never execute")');
  await search.press("Enter");
  assert.equal(await page.textContent("#palette-count"),"No matching actions");
  assert.ok(!received.includes("never execute"));
  // A scoped search should never accidentally launch the similarly named command.
  await search.fill("?mapper");
  assert.match(await current.textContent(), /Mapper and room dataHelp/);
  await search.press("Enter");
  await page.waitForSelector("#game-help details[open] h3:focus");
  await page.keyboard.press("Escape");
  await field.press("Control+k");
  await search.fill("@mapper");
  assert.match(await current.textContent(), /Preferences/);
  await search.fill(">mapper");
  assert.equal(await current.count(), 0);
  await search.fill(">triggers");
  assert.match(await current.textContent(), /TriggersToolbox/);
  await search.fill("?triggers");
  assert.match(await current.textContent(), /Triggers and highlightsHelp/);
  await search.press("Control+k");
  await search.fill("*");
  assert.equal(await page.locator("#palette-results [role=option]").count(), 2);
  await search.fill("*trigger");
  assert.match(await current.textContent(), /★ Triggers and highlightsHelp/);
  await page.click("#palette-pin");
  assert.equal(await current.count(), 0);
  await search.fill("*");
  assert.match(await current.textContent(), /★ 3D preview/);
  await search.press("Control+k");
  assert.match(await status.textContent(), /No pins yet/);
  assert.ok(await page.isDisabled("#palette-pin"));
  assert.ok(!received.includes("?mapper"));
  const key = page.locator("#palette-key");
  await page.click("#palette-bindings");
  assert.match(await status.textContent(),/No shortcuts yet/);
  await search.fill("3d preview");
  await key.selectOption("Digit4");
  await search.fill("?triggers");
  assert.ok(await key.locator("option[value=Digit4]").isDisabled());
  await search.fill("ctrl+shift+4");
  assert.match(await current.textContent(), /3D preview.*Ctrl\+Shift\+4/);
  await key.selectOption("Digit5");
  assert.equal(await current.count(),0);
  await search.press("Escape");
  await search.press("Escape");
  await field.press("Control+Shift+4");
  assert.equal(await page.locator("dialog[open]").count(),0);
  await field.press("Control+Shift+5");
  await page.waitForSelector("#settings-map input[name=perspective]:focus");
  await page.click("#display-close");
  assert.equal(await field.inputValue(),"north then east");
  await field.press("Control+k");
  await search.fill("ctrl+shift+5");
  await key.selectOption("");
  assert.equal(await current.count(),0);
  await search.fill("?mapper");
  await key.selectOption("Digit5");
  await search.fill(">triggers");
  await key.selectOption("Digit2");
  await search.press("Control+k");
  const action = page.locator("#automation-triggers");
  await action.evaluate(e=>e.hidden=true);
  await page.click("#palette-bindings");
  assert.equal(await search.inputValue(),"#");
  assert.match(await current.textContent(),/Ctrl\+Shift\+2.*Unavailable/);
  await search.press("Enter");
  assert.ok(await search.isVisible());
  await search.press("ArrowDown");
  await search.press("Enter");
  assert.ok(await key.evaluate(e=>e===document.activeElement));
  assert.match(await current.textContent(),/Mapper.*Ctrl\+Shift\+5/);
  await page.click("#palette-result-0");
  await key.selectOption("");
  assert.equal(await key.inputValue(),"Digit5");
  await search.fill("*");
  await page.click("#palette-result-0");
  assert.match(await current.textContent(),/Unavailable/);
  await page.click("#palette-pin");
  assert.equal(await current.count(),0);
  await action.evaluate(e=>e.hidden=false);
  await search.fill("#mapper");
  const preferences=path.join(home,"action-palette.json");
  assert.ok(!fs.existsSync(preferences));
  await search.press("Control+k");
  await page.click("#palette-save");
  await page.waitForFunction(()=>document.getElementById("palette-feedback").textContent==="Saved to profile");
  assert.deepEqual(JSON.parse(fs.readFileSync(preferences,"utf8")),{
    revision:1,pins:["help:mapper"],shortcuts:{Digit5:"help:mapper"}
  });
  await key.selectOption("Digit8");
  await page.click("#palette-restore");
  assert.equal(await key.inputValue(),"Digit5");
  await page.goto("about:blank");
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await field.press("Control+Shift+5");
  await page.waitForSelector("#game-help details[open] h3:focus");
  await page.keyboard.press("Escape");
  await field.press("Control+k");
  await search.fill("*mapper");
  assert.match(await current.textContent(),/★ Mapper and room data/);
  await search.fill("=76543+21");
  assert.ok(await key.isDisabled());
  assert.equal(await status.textContent(),"Result: 76564");
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#line[type=password]");
  assert.ok(await search.isHidden());
  assert.equal(await status.textContent(),"");
  assert.equal(await search.inputValue(),"");
  await field.press("Control+k");
  assert.ok(await search.isHidden());
  await field.press("Control+Shift+5");
  assert.equal(await page.locator("dialog[open]").count(),0);
  assert.deepEqual(errors,[]);
  console.log("Action palette, calculator, settings focus, pins, recent actions, shortcut search, Help, draft retention and privacy passed");
} finally {
  child?.kill();
  socket?.destroy();
  child?.stderr?.destroy();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true,force:true});
}
