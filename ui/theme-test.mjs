// Check Auto, fixed modes, launch defaults, explicit colors and persistence.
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
import { readability } from "./readability.mjs";

const client = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
const browser = await chromium.launch({executablePath:process.env.CHROMIUM,headless:true});
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-theme-"));
const script = path.join(home,"window.lua");
fs.writeFileSync(script,`assert(openUserWindow("Crew")) echoUserWindow("Crew","Aye") enableCommandLine("Crew")`);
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
    let diagnostics = "";
    const peer = once(server,"connection");
    child = spawn(client,["127.0.0.1",String(server.address().port),"--home",home,"--web","--script",script],
      {env:{...process.env,MIST_UI_THEME:round===3?"light":"auto"},stdio:["ignore","ignore","pipe"]});
    child.stderr.on("data",chunk=>diagnostics+=chunk);
    await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostics));
    [socket] = await peer;
    socket.resume();
    const page = await browser.newPage({colorScheme:round===1?"light":"dark"});
    page.setDefaultTimeout(15000);
    await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
    await page.waitForSelector("#status.live");
    const options = page.locator("#options-menu summary");
    const theme = page.locator("[name=theme]");
    const check = value=>page.waitForFunction(v=>document.documentElement.dataset.theme===v,value);
    const color = selector=>page.locator(selector).evaluate(n=>getComputedStyle(n).backgroundColor);
    async function open() {
      await options.click();
      await page.click("#display-open");
      await page.click("#pref-appearance");
    }
    async function finish(action) {
      await page.click("#display-"+action);
      await page.waitForSelector("#display",{state:"hidden"});
    }
    socket.write("Hello from the castle.\r\n\x1b[31mRed door\x1b[0m\r\n");
    await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Red door"));
    if (round===1) {
      await check("light");
      assert.equal(await color("#log"),"rgb(255, 255, 255)");
      await open();
      assert.equal(await theme.inputValue(),"auto");
      await page.emulateMedia({colorScheme:"dark"});
      await check("dark");
      assert.equal(await color("#log"),"rgb(0, 0, 0)");
      assert.equal(await page.inputValue("[name=luaBackground]"),"#1a1c20");
      await page.emulateMedia({colorScheme:"light"});
      await check("light");
      const changes = page.locator("#pref-changes");
      assert.equal(await changes.innerText(),"Changes (0)");
      await theme.selectOption("dark");
      assert.equal(await changes.innerText(),"Changes (1)");
      await page.click("#pref-access");
      const motion = page.locator("[name=reduceMotion]");
      await motion.click();
      assert.equal(await changes.innerText(),"Changes (2)");
      await changes.click();
      assert.equal(await page.locator("#pref-pages fieldset:visible").count(),2);
      assert.ok(await theme.isVisible() && await motion.isVisible());
      await motion.click();
      await theme.selectOption("auto");
      assert.equal(await changes.innerText(),"Changes (0)");
      await page.keyboard.press("Escape");
      assert.ok(await motion.isVisible());
      await changes.click();
      assert.ok(await page.isVisible("#pref-empty"));
      await page.fill("#pref-search","theme");
      assert.ok(await theme.isVisible());
      await theme.selectOption("dark");
      await finish("close");
      await check("light");
      await open();
      await theme.selectOption("dark");
      await finish("apply");
      await check("dark");
      assert.equal(await color("#log"),"rgb(0, 0, 0)");
      await open();
      await theme.selectOption("light");
      await page.locator("[name=background]").evaluate(e=>{
        e.value="#112233";
        e.dispatchEvent(new Event("input",{bubbles:true}));
      });
      await finish("save");
      await check("light");
    } else if (round===2) {
      await check("light");
      assert.equal(await color("#log"),"rgb(17, 34, 51)");
      await open();
      assert.equal(await theme.inputValue(),"light");
      await theme.selectOption("auto");
      await finish("save");
      await check("dark");
      await page.emulateMedia({colorScheme:"light"});
      await check("light");
      assert.equal(await color("#log"),"rgb(17, 34, 51)");
      // The Save button once had white text on the light theme's pale toolbar.
      await page.keyboard.press("Alt+e");
      await page.click("#ae-add");
      await page.fill("#ae-name","Contrast");
      await page.fill("#ae-source","send('look')");
      await page.waitForSelector("#ae-save:enabled");
      await page.mouse.move(0,0);
      for (const mode of ["light","dark"]) {
        await page.emulateMedia({colorScheme:mode});
        await check(mode);
        const ratios = await page.locator("#automation-editor").evaluate(readability);
        assert.ok(ratios.some(([name])=>name==="ae-save"),"Save was not measured");
        assert.deepEqual(ratios.filter(([,ratio])=>ratio<4.5),[],`${mode} theme buttons are hard to read`);
      }
      await page.emulateMedia({colorScheme:"light"});
      await page.click("#ae-save");
      await page.waitForSelector("#ae-close:enabled");
      await page.click("#ae-close");
      await page.waitForSelector("#automation-editor",{state:"detached"});
      // A script window's title and buttons once kept the dark theme's backgrounds under dark text.
      await page.locator("#panels .panel-bar strong").waitFor();
      for (const mode of ["light","dark"]) {
        await page.emulateMedia({colorScheme:mode});
        await check(mode);
        const ratios = await page.locator("#panels .userwindow").evaluate(readability,true);
        assert.ok(ratios.some(([name])=>name==="Crew"),"The window title was not measured");
        assert.deepEqual(ratios.filter(([,ratio])=>ratio<4.5),[],`${mode} theme script window is hard to read`);
        const line = await page.locator("#panels .commandline input").evaluate(n=>getComputedStyle(n).color);
        assert.equal(line,"rgb(220, 231, 233)",`${mode} theme window command line`);
      }
      fs.unlinkSync(path.join(home,"display.json"));
    } else {
      await check("light");
      await open();
      assert.equal(await theme.inputValue(),"");
      await theme.selectOption("auto");
      await finish("apply");
      await check("dark");
    }
    const exit = once(child,"exit");
    await quit(diagnostics);
    await exit;
    await page.close();
    child = null;
  }
  console.log("Theme system changes, explicit overrides, launch default, persistence and editor contrast passed");
} finally {
  socket?.destroy();
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
