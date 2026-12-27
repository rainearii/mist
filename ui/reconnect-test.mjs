// A closed game offers the Reconnect key that is set in Preferences.
import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";
import { quit } from "./quit.mjs";

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-reconnect-"));
const sockets = [];
const server = net.createServer(socket => { sockets.push(socket); socket.on("error",()=>{}); });
let child;
async function until(check, message) {
  for (let i=0; i<200; i++) {
    if (check()) return;
    await pause(50);
  }
  throw Error(message);
}
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home],
    {stdio:["ignore","ignore","pipe"]});
  let diagnostic = "";
  child.stderr.on("data",bytes=>diagnostic+=bytes);
  await until(()=>sockets.length===1 && /Console: \S+#[0-9a-f]{64}/.test(diagnostic),diagnostic);
  const page = await browser.newPage();
  page.setDefaultTimeout(8000);
  const errors = [];
  page.on("pageerror",error=>errors.push(error));
  await page.goto(diagnostic.match(/Console: (\S+)/)[1]);
  const field = page.locator("#line"), button = page.locator("#reconnect");
  await page.waitForSelector("#line:enabled");
  const drop = async expected => {
    sockets.at(-1).end("Farewell\r\n");
    await page.waitForSelector("#reconnect:enabled",{state:"attached"});
    await page.waitForFunction(text=>document.getElementById("log").textContent.includes(text),expected);
  };
  const online = async count => {
    await until(()=>sockets.length===count,"No new connection");
    await page.waitForSelector("#reconnect:disabled",{state:"attached"});
    await page.waitForFunction(()=>document.getElementById("status").textContent==="Connected");
  };
  const setKey = async key => {
    await page.click("#options-menu summary");
    await page.click("#display-open");
    await page.click("#pref-shortcuts");
    await page.selectOption("#bind-reconnect",key);
    await page.click("#display-apply");
    await page.locator("#display").waitFor({state:"hidden"});
  };

  // One place, in the menu and on the toolbar, that shows what applies.
  const swap = page.locator("#toolbar .swap");
  const showing = () => page.evaluate(() => {
    const menu = document.getElementById("games-menu"), was = menu.open;
    menu.open = true;
    const seen = selector => Array.from(document.querySelectorAll(selector))
      .filter(entry => entry.checkVisibility({visibilityProperty:true})).map(entry => entry.textContent.trim());
    const found = [seen("#quit,#reconnect"),seen('#toolbar :is([data-for="quit"],[data-for="reconnect"])')];
    menu.open = was;
    return found.map(names => names.join()).join(" ");
  });
  const settled = () => pause(500); // Clicks count again.
  assert.equal(await showing(),"Disconnect Disconnect");
  const width = (await swap.boundingBox()).width;
  const asked = [];
  page.on("dialog",dialog => { asked.push(dialog.message()); return dialog.dismiss(); });
  await page.click('#toolbar [data-for="quit"]');
  await until(()=>asked.length===1,"Disconnect did not ask");

  // Connected: the key does nothing.
  assert.ok(await button.isDisabled());
  await field.press("Alt+r");
  await pause(200);
  assert.equal(sockets.length,1);

  await drop("Disconnected. Type /reconnect or press Alt+R to try again.");
  assert.equal(await showing(),"Reconnect Reconnect");
  assert.equal((await swap.boundingBox()).width,width);
  await field.fill("look");
  await field.press("Enter");
  assert.match(await page.textContent("body"),/Disconnected\. Type \/reconnect or press Alt\+R\./);
  await field.press("Alt+r");
  await online(2);
  assert.equal(await showing(),"Disconnect Disconnect");
  assert.equal(await field.inputValue(),"");

  await setKey("Shift+F9");
  await drop("Disconnected. Type /reconnect or press Shift+F9 to try again.");
  await field.press("Alt+r");
  await pause(200);
  assert.equal(sockets.length,2);
  await field.press("Shift+F9");
  await online(3);

  await setKey("");
  await drop("Disconnected. Type /reconnect to try again.");
  await page.click("#menubar summary >> nth=0");
  await settled();
  await button.click();
  await online(4);

  // The button changes under the pointer: that click does nothing.
  await settled();
  asked.length = 0;
  const box = await swap.boundingBox();
  await page.mouse.move(box.x+box.width/2,box.y+box.height/2);
  await page.evaluate(() => {
    window.swaps = [];
    new MutationObserver(() => swaps.push(document.getElementById("quit").hasAttribute("data-swapped")))
      .observe(document.getElementById("quit"),{attributeFilter:["data-swapped"]});
  });
  await page.evaluate(() => setStatus(false,"Disconnected",false,true));
  await page.mouse.down();
  await page.mouse.up();
  await page.evaluate(() => setStatus(true,"Connected"));
  await page.mouse.down();
  await page.mouse.up();
  await pause(200);
  assert.deepEqual([await page.evaluate(() => swaps),sockets.length,asked],[[true,false],4,[]]);
  // The keyboard is not held up, and stays in the same place.
  await page.focus('#toolbar [data-for="quit"]');
  await page.evaluate(() => setStatus(false,"Disconnected",false,true));
  const focused = () => page.evaluate(() => document.activeElement.dataset.for ?? document.activeElement.id);
  assert.equal(await focused(),"reconnect");
  await page.evaluate(() => setStatus(true,"Connected"));
  assert.equal(await focused(),"quit");
  await page.keyboard.press("Enter");
  await until(()=>asked.length===1,"The key did nothing");
  // While Mist redials the last one stays, and Disconnect still ends the session. A missed answer changes nothing.
  const state = () => page.evaluate(() => ["quit","reconnect"].map(id => document.getElementById(id).disabled));
  await page.evaluate(() => setStatus(false,"Reconnecting",true));
  assert.deepEqual(await state(),[false,true]);
  await page.evaluate(() => setStatus(false,"Reconnecting"));
  assert.deepEqual(await state(),[false,true]);
  await page.evaluate(() => setStatus(false,"Disconnected"));
  assert.deepEqual(await state(),[false,true]);
  assert.equal(await showing(),"Disconnect Disconnect");
  await page.evaluate(() => setStatus(true,"Connected"));
  assert.deepEqual(errors,[]);
  const exited = once(child,"exit");
  await quit(diagnostic);
  await exited;
  child = null;
  console.log("Reconnect key, message, and menu item passed");
} finally {
  child?.kill();
  for (const socket of sockets) socket.destroy();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true,force:true});
}
