// Build the Rust binary first. Set CHROMIUM to a local executable.
import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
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
let child;
try {
  const pathName=path.join(home,"voyage.dat");
  const chunks=[];
  // Cross the 32-packet processing limit with UTF-8 split over multiple packets.
  const split=Array.from(Buffer.from("The waves roll past the ship and over the deck 🌊\r\n"),
    byte=>[0,Buffer.from([byte])]);
  const packets=[[0,"Harbour\r\n"],...split,[10000,"At sea\r\n"],[0,"Windy\r\n"],
    [60000,"Island\r\n"],[8000,Buffer.concat([
      Buffer.from([255,251,91]),
      Buffer.from("\x1b[6z<!EN port 'Dawn'><SEND href='sail'>Old pier</SEND>\r\n"+
        "waves\r\n".repeat(410)+"Landfall at &port;\r\n")
    ])]];
  for(const [ms,line] of packets){
    const payload=Buffer.from(line);
    const header=Buffer.alloc(8);
    header.writeInt32BE(ms);
    header.writeInt32BE(payload.length,4);
    chunks.push(header,payload);
  }
  fs.writeFileSync(pathName,Buffer.concat(chunks));
  const script=path.join(home,"weather.lua");
  fs.writeFileSync(script,'setConfig("undoServerWrapWidth",20); setConfig("undoServerWrap",true); tempExactMatchTrigger("Windy", function() echo("Reef sails!\\n") end)');
  child=spawn(binary,["--replay",pathName,"--home",home,"--script",script,"--web"],{stdio:["ignore","ignore","pipe"]});
  let diagnostics="";
  child.stderr.on("data",chunk=>diagnostics+=chunk.toString());
  await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostics));
  const page=await browser.newPage();
  const errors=[];
  page.on("pageerror", e=>errors.push(e));
  page.setDefaultTimeout(6000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#replay-controls:visible");
  assert.equal(await page.locator("#entry").isVisible(),false);
  assert.equal(await page.locator("#status").textContent(),"Paused");
  await page.locator("#replay-step").click();
  await page.getByText("Harbour",{exact:false}).first().waitFor();
  const time = page.getByRole("textbox", {name:"Jump to recorded time"});
  for (const [invalid,message] of [["0:60","Enter seconds"], ["00:01:19","exceeds"], ["-1","Enter seconds"], ["0.0001","Enter seconds"]]) {
    await time.fill(invalid);
    await time.press("Enter");
    assert.ok((await page.locator("#replay-error").textContent()).includes(message));
    assert.equal(await time.getAttribute("aria-invalid"),"true");
  }
  await time.fill("0.125");
  await time.press("Enter");
  await page.waitForFunction(()=>document.querySelector("#replay-clock").textContent==="0:00.125 / 1:18");
  assert.equal(await time.getAttribute("aria-invalid"),"false");
  assert.ok((await page.locator("#log").textContent()).includes("deck 🌊"));
  await page.locator("#replay-forward10").click();
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Reef sails!"));
  assert.ok((await page.locator("#log").textContent()).includes("deck 🌊"));
  assert.equal(await page.locator("#status").textContent(),"Paused");
  assert.equal(await page.locator("#replay-clock").textContent(),"0:10.125 / 1:18");
  await time.fill("0:09");
  await time.press("Enter");
  assert.equal(await page.locator("#rewind button:focus").textContent(),"Cancel");
  await page.locator("#rewind-cancel").click();
  assert.equal(await page.locator("#replay-clock").textContent(),"0:10.125 / 1:18");
  await time.fill("0:00:11");
  await page.locator("#replay-jump").click();
  await page.waitForFunction(()=>document.querySelector("#replay-clock").textContent==="0:11 / 1:18");
  assert.equal((await page.locator("#log").textContent()).split("Reef sails!").length,2);
  assert.equal(await page.locator("#replay-progress").evaluate(e=>e.value),packets.length-2);
  await page.locator("#replay-toggle").click();
  await page.waitForFunction(()=>document.querySelector("#status").textContent==="Playing");
  await page.locator("#replay-forward60").click();
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Island"));
  assert.equal(await page.locator("#status").textContent(),"Playing");
  await page.locator("#replay-toggle").click();
  await page.waitForFunction(()=>document.querySelector("#status").textContent==="Paused");
  await pause(300);
  assert.equal(await page.locator("#replay-progress").evaluate(e=>e.value),packets.length-1);
  await page.locator("#replay-rate").selectOption("32");
  await page.locator("#replay-toggle").click();
  await page.waitForFunction(()=>document.querySelector("#status").textContent==="Finished");
  assert.ok((await page.locator("#log").textContent()).includes("Landfall at Dawn"));
  // A replay offers only the copy items.
  await page.evaluate(()=>{
    window.copied=[];
    navigator.clipboard.writeText=async text=>{ window.copied.push(text); };
  });
  const landfall=page.locator("#log span").filter({hasText:"Landfall at Dawn"}).last();
  await landfall.evaluate(e=>getSelection().selectAllChildren(e));
  await landfall.click({button:"right"});
  const items=await page.locator("#link-menu button").allTextContents();
  assert.equal(items[0],"Copy");
  assert.ok(items.every(item=>item.startsWith("Copy")),items.join());
  await page.getByRole("menuitem",{name:"Copy",exact:true}).click();
  assert.deepEqual(await page.evaluate(()=>window.copied),[(await landfall.textContent()).trim()]);
  await page.locator("#menu-find").evaluate(button=>button.click());
  await page.locator("#find-input").fill("Old pier");
  await page.locator("#find-earlier").click();
  await page.locator("#find-return").waitFor();
  assert.equal(await page.locator("#find-count").textContent(),"1 / 1");
  await page.locator("#find-close").click();
  assert.ok((await page.locator("#log").textContent()).includes("Landfall at Dawn"));
  await page.locator("#scroll-older").click();
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Old pier"));
  assert.equal(await page.locator("#log .mxp-suggestion").count(),0);
  await page.locator("#latest").click();
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Landfall at Dawn"));
  assert.ok(await page.locator("#replay-toggle").isDisabled());
  assert.ok(await time.isEnabled());
  const initialScript=fs.readFileSync(script);
  fs.writeFileSync(script,'error("restart refused")');
  await page.locator("#replay-restart").click();
  await page.locator("#rewind-confirm").click();
  await page.waitForFunction(()=>document.querySelector("#notice").textContent.includes("restart failed"));
  assert.ok((await page.locator("#log").textContent()).includes("Landfall at Dawn"));
  fs.writeFileSync(script,initialScript);
  // Rewind uses the originally validated recording, even if the path changed.
  fs.writeFileSync(pathName,"not a recording");
  await time.fill("0:10");
  await time.press("Enter");
  await Promise.all([page.waitForEvent("load"),page.locator("#rewind-confirm").click()]);
  await page.waitForFunction(()=>document.querySelector("#replay-clock").textContent==="0:10 / 1:18");
  assert.equal(await page.locator("#status").textContent(),"Paused");
  assert.equal(await page.locator("#replay-rate").inputValue(),"32");
  // "Windy" is long enough at width 20 to wait 300 ms for a continuation.
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Reef sails!"));
  const rebuilt = await page.locator("#log").textContent();
  assert.equal(rebuilt.split("Reef sails!").length,2);
  assert.ok(!rebuilt.includes("Island"));
  await page.evaluate(()=>post({type:"replay",action:"forward60",generation:0}));
  await pause(250);
  assert.equal(await page.locator("#replay-clock").textContent(),"0:10 / 1:18");
  await page.locator("#replay-restart").click();
  await Promise.all([page.waitForEvent("load"),page.locator("#rewind-confirm").click()]);
  await page.waitForFunction(()=>document.querySelector("#replay-clock").textContent==="0:00 / 1:18");
  assert.ok(!(await page.locator("#log").textContent()).includes("Harbour"));
  await page.locator("#replay-step").click();
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Harbour"));

  const gaps = page.locator("#replay-idle-cap");
  assert.equal(await gaps.inputValue(), "");
  await gaps.selectOption("2000");
  await page.waitForFunction(()=>current.replay.idle_cap_ms===2000);
  await gaps.selectOption("");
  await page.waitForFunction(()=>current.replay.idle_cap_ms===null);
  await page.locator("#replay-rate").selectOption("0.25");
  await gaps.selectOption("0");
  await page.waitForFunction(()=>current.replay.idle_cap_ms===0 && current.replay.speed===0.25);
  await page.locator("#replay-toggle").click();
  await page.waitForFunction(()=>document.querySelector("#status").textContent==="Finished");
  assert.equal(await page.locator("#replay-clock").textContent(),"1:18 / 1:18");
  assert.equal(await page.locator("#replay-progress").evaluate(e=>e.value),packets.length);
  assert.deepEqual(errors,[]);
  await page.click("#games-menu summary");
  await page.locator("#quit").click();
  console.log("Offline playback, timed jumps, split UTF-8, triggers, stepping, pause, rate change and final frame passed");
} finally {
  child?.kill();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
