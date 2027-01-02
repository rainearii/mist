// The text cursor blinks while the player types and stands still after ten seconds without a key or a click.
import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";

const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-caret-"));
let child, diagnostic = "";
const server = net.createServer(s => { s.on("error",()=>{}); s.resume(); });
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
  child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home],{stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk => diagnostic += chunk);
  for (let i=0; i<400 && !diagnostic.includes("Console: "); i++) await pause(50);
  const page = await browser.newPage();
  page.setDefaultTimeout(7000);
  await page.clock.install();
  await page.goto(diagnostic.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  const caret = () => page.evaluate(() => getComputedStyle(document.getElementById("line")).caretAnimation);
  const wait = ms => page.clock.fastForward(ms);

  await page.click("#line");
  assert.equal(await caret(),"auto","blinks after a click");
  await wait(9000);
  assert.equal(await caret(),"auto","still blinks after nine seconds");
  await page.keyboard.press("a");
  await wait(9000);
  assert.equal(await caret(),"auto","a key starts the ten seconds again");
  await wait(1500);
  assert.equal(await caret(),"manual","stands still after ten seconds");
  await page.keyboard.press("b");
  assert.equal(await caret(),"auto","a key makes it blink again");
  await wait(10500);
  assert.equal(await caret(),"manual");
  await page.click("#line");
  assert.equal(await caret(),"auto","a click makes it blink again");
  // Typing and Backspace reach the command from elsewhere on the page, without a click on it.
  const line = () => page.inputValue("#line"), away = () => page.evaluate(() => document.activeElement.blur());
  await page.fill("#line","nort");
  await away();
  await page.keyboard.press("Backspace");
  assert.equal(await line(),"nor","the first Backspace already deletes");
  assert.equal(await page.evaluate(() => document.activeElement.id),"line");
  await page.keyboard.press("Backspace");
  assert.equal(await line(),"no");
  await away();
  await page.keyboard.press("w");
  assert.equal(await line(),"now");
  // A command that was sent is selected, and goes as a whole.
  await page.keyboard.press("Enter");
  await away();
  await page.keyboard.press("Backspace");
  assert.equal(await line(),"");
  // Other fields keep their own Backspace.
  await page.fill("#line","west");
  await page.keyboard.press("Control+f");
  await page.keyboard.type("ab");
  await page.keyboard.press("Backspace");
  assert.equal(await line(),"west");
  console.log("Text cursor at rest: PASS");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true,force:true});
}
