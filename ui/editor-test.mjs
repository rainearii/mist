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
  const script = path.join(home, "windows.lua");
  fs.writeFileSync(script,`
    local roster=Geyser.List:new{name="roster", x=20,y=230,width=200,height=85,selectionMode="single",
      onSelectionChange=function(_,item,selected)
        if selected then send("select "..item.name,false) end
      end}
    roster:addItem{name="alpha",height=28,message="Alpha"}
    roster:addItem{name="bravo",height=28,message="Bravo"}
    createGauge("energy",200,20,20,330,"Energy","green")
    setGauge("energy",25,100)
    Geyser.Button:new{name="charge",x=20,y=370,width=100,height=32,twoState=true,
      clickFunction=function() setGauge("energy",100,100) end,
      downFunction=function() setGauge("energy",25,100) end}
    local notes = Geyser.TextEdit:new{name="notes",x=20,y=25,width=320,height=125}
    notes:setPlaceholder("Captain's log")
    notes:setStyleSheet("QPlainTextEdit {color: #aabbcc; background-color: #192328;}")
    notes:setFont("monospace")
    notes:setFontSize(12)
    local save = Geyser.Label:new{name="save",x=20,y=160,width=80,height=32}
    save:echo("Save")
    save:setClickCallback(function()
      if notes:getText()=="first\\nsecond\\tβ" then
        send("saved",false)
        notes:setReadOnly(true)
        notes:setText("<b>saved</b>")
      end
    end)
    local gauge = Geyser.Label:new{name="hp",x=150,y=160,width=80,height=32}
    setLabelAccessibleName("hp","Health")
    setLabelAccessibleValue("hp",10,0,20)
    setLabelLiveRegion("hp","polite")
    tempExactMatchTrigger("Reset",function()
      notes:clear()
      notes:setReadOnly(false)
      notes:setTabMovesFocus(true)
      clearLabelAccessibleValue("hp")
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
  const field = page.locator("[data-name=notes] textarea");
  await field.waitFor();
  assert.equal(await field.getAttribute("placeholder"),"Captain's log");
  assert.equal(await field.evaluate(el => getComputedStyle(el).color),"rgb(170, 187, 204)");
  const gauge = page.getByRole("progressbar",{name:"Health"});
  assert.equal(await gauge.getAttribute("aria-valuenow"),"10");
  assert.equal(await gauge.getAttribute("aria-valuemax"),"20");
  assert.equal(await gauge.getAttribute("aria-live"),"polite");
  await field.fill("first");
  await field.press("End");
  await field.press("Enter");
  await field.pressSequentially("second");
  await field.press("Tab");
  await page.keyboard.insertText("β");
  assert.equal(await field.inputValue(),"first\nsecond\tβ");
  await page.locator("[data-name=save]").click();
  await until(() => received.includes("saved\r\n"));
  assert.ok(!received.includes("first"));
  await page.waitForFunction(() => document.querySelector(".textedit textarea")?.readOnly);
  assert.equal(await field.inputValue(),"<b>saved</b>");
  socket.write("Reset\r\n");
  await gauge.waitFor({state:"detached"});
  assert.equal(await field.inputValue(),"");
  assert.equal(await field.isEditable(),true);
  await field.press("Tab");
  assert.equal(await field.evaluate(el => document.activeElement === el),false);
  await page.locator("[data-name=alpha]").click();
  await until(() => received.includes("select alpha\r\n"));
  await page.locator("[data-name=bravo]").click();
  await until(() => received.includes("select bravo\r\n"));
  const barWidth = width => page.waitForFunction(expected =>
    document.querySelector("[data-name=energy_front]")?.offsetWidth === expected, width);
  await barWidth(50);
  await page.locator("[data-name=charge]").click();
  await barWidth(200);
  await page.locator("[data-name=charge]").click();
  await barWidth(50);
  assert.deepEqual(errors,[]);
  console.log("Multiline editor sync, keyboard, readonly, style, accessibility, list selection and gauge button checks passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
