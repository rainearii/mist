// Two games started by the connection manager share one theme, saved or not.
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
const root = fs.mkdtempSync(path.join(os.tmpdir(),"mist-shared-theme-"));
const file = path.join(root,"theme");
const saved = ()=>fs.readFileSync(file,"utf8").trim();
const children = [];
const server = net.createServer(socket=>socket.resume());
async function start(name) {
  const home = path.join(root,name);
  fs.mkdirSync(home,{recursive:true});
  let diagnostics = "";
  const child = spawn(client,["127.0.0.1",String(server.address().port),"--home",home,"--web"],
    {env:{...process.env,MIST_UI_THEME:"auto",MIST_UI_THEME_FILE:file},stdio:["ignore","ignore","pipe"]});
  children.push(child);
  child.stderr.on("data",chunk=>diagnostics+=chunk);
  for (let i=0;i<200 && !/Console: .*#[0-9a-f]{64}/.test(diagnostics);i++) await pause(50);
  const page = await browser.newPage({colorScheme:"dark"});
  page.setDefaultTimeout(8000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#status.live");
  return {
    page, home, theme:page.locator("[name=theme]"), display:path.join(home,"display.json"),
    check:value=>page.waitForFunction(v=>document.documentElement.dataset.theme===v,value),
    async open() {
      await page.locator("#options-menu summary").click();
      await page.click("#display-open");
      await page.click("#pref-appearance");
    },
    async finish(action) {
      await page.click("#display-"+action);
      await page.waitForSelector("#display",{state:"hidden"});
    },
    async stop() {
      const exit = once(child,"exit");
      await quit(diagnostics);
      await exit;
      await page.close();
    }
  };
}
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  fs.writeFileSync(file,"light\n");
  // The mode that an older version kept in this profile no longer counts.
  const first = await start("One");
  await first.check("light");
  await first.open();
  await first.theme.selectOption("dark");
  await first.finish("save");
  await first.stop();
  const old = JSON.parse(fs.readFileSync(first.display,"utf8"));
  assert.equal(old.interface.theme ?? null,null,"The shared mode went into the profile");
  old.interface.theme = "light";
  fs.writeFileSync(first.display,JSON.stringify(old));

  const one = await start("One"), two = await start("Two");
  await one.check("dark");
  await two.check("dark");
  await one.open();
  assert.equal(await one.theme.inputValue(),"dark");
  assert.ok(await one.page.isVisible("#theme-shared"));
  assert.ok(await one.page.locator("[name=theme] option").first().evaluate(o=>o.hidden),"Launcher default is still offered");
  await one.theme.selectOption("light");
  await one.finish("apply");
  await one.check("light");
  await two.check("light");
  assert.equal(saved(),"light");
  // Saving something else keeps the old mode, which an older version would need.
  await one.open();
  await one.page.click("#pref-access");
  await one.page.locator("[name=reduceMotion]").click();
  await one.finish("save");
  assert.equal(JSON.parse(fs.readFileSync(one.display,"utf8")).interface.theme,"light");

  // A state reply from before a save does not undo it.
  await one.open();
  let release, held = new Promise(done=>release=done), holding = new Promise(done=>{
    one.page.route("**/state",async route=>{
      const response = await route.fetch();
      done();
      await held;
      await route.fulfill({response});
    },{times:1});
  });
  await holding;
  await one.page.evaluate(()=>{
    window.seen=[];
    new MutationObserver(()=>window.seen.push(document.documentElement.dataset.theme))
      .observe(document.documentElement,{attributes:true,attributeFilter:["data-theme"]});
  });
  await one.theme.selectOption("dark");
  await one.page.click("#display-apply");
  await one.check("dark");
  release();
  await one.page.waitForSelector("#display",{state:"hidden"});
  assert.deepEqual([...new Set(await one.page.evaluate(()=>window.seen))],["dark"]);
  fs.writeFileSync(file,"light\n");
  await one.check("light");

  // The connection manager changes it while preferences are open.
  await one.open();
  await two.open();
  await two.theme.selectOption("auto");
  fs.writeFileSync(file,"dark \n");
  await one.check("dark");
  await two.check("dark");
  assert.equal(await one.theme.inputValue(),"dark");
  await one.theme.dispatchEvent("change");
  assert.equal(await one.page.innerText("#pref-changes"),"Changes (0)","The new mode counts as an edit");
  assert.equal(await two.theme.inputValue(),"auto","An unsaved choice was lost");
  assert.equal(await two.page.innerText("#pref-changes"),"Changes (1)");
  await one.finish("close");
  await two.finish("close");
  assert.equal(saved(),"dark","Close saved the choice");

  // Auto follows the system, and a damaged file changes nothing.
  fs.writeFileSync(file,"auto \n");
  await one.page.emulateMedia({colorScheme:"light"});
  await one.check("light");
  await two.check("dark");
  fs.writeFileSync(file,"light\n");
  await two.check("light");
  fs.writeFileSync(file,"blue\n");
  await pause(1000);
  await two.check("light");
  const script = await two.page.evaluate(()=>fetch("/theme.js").then(r=>r.text()));
  assert.ok(script.startsWith("const launchTheme = 'light', themeIsShared = true;"),"Damage ended the sharing");
  fs.writeFileSync(file,"dark \n");

  // A reload paints the current mode at once, not the one the game started with.
  await two.check("dark");
  fs.writeFileSync(file,"light\n");
  await pause(400);
  await two.page.goto(two.page.url().replace(/#.*/,"")+"theme.js");
  assert.match(await two.page.innerText("body"),/launchTheme = 'light', themeIsShared = true/);

  // Without the file's folder the choice cannot be saved, and the dialog says so.
  await one.check("light");
  await one.open();
  await one.theme.selectOption("dark");
  fs.rmSync(file);
  fs.mkdirSync(file);
  await one.page.click("#display-save");
  await one.page.waitForFunction(()=>document.querySelector("#display-status").textContent.startsWith("Change unconfirmed"));
  await one.check("light");
  fs.rmdirSync(file);
  await one.finish("save");
  assert.equal(saved(),"dark");
  await one.stop();
  await two.stop();
  console.log("Shared theme: live in every game, dialog, old profile modes, damage and failed saves passed");
} finally {
  for (const child of children) child.kill();
  server.close();
  await browser.close();
  fs.rmSync(root,{recursive:true});
}
