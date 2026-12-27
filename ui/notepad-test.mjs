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
// Shared, because closing the only page of a context also drops its last request.
const context = await browser.newContext({viewport:{width:1000,height:700}});
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-notes-"));
const notes = path.join(home,"notes.txt");
let child, diagnostic = "", received = "";
const server = net.createServer(s => { s.on("error",()=>{}); s.on("data",chunk => received += chunk); });
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
  child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home],{stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk => diagnostic += chunk);
  for (let i=0; i<400 && !diagnostic.includes("Console: "); i++) await pause(50);
  const url = diagnostic.match(/Console: (\S+)/)[1];
  const visit = async () => {
    const page = await context.newPage();
    page.setDefaultTimeout(7000);
    await page.goto(url);
    await page.waitForSelector("#line:enabled");
    return page;
  };
  const status = (page,text) => page.waitForFunction(text => document.getElementById("notepad-status").textContent.includes(text),text);
  const page = await visit();
  await page.click("#tools-menu summary");
  await page.click("#notepad-open");
  await page.waitForSelector("#notepad-text:focus:not([readonly])");
  assert.ok(!fs.existsSync(notes),"opening the notepad must not create a file");
  await page.keyboard.type("Key is under the mat");
  await status(page,"Saved");
  assert.equal(fs.readFileSync(notes,"utf8"),"Key is under the mat");
  if (process.env.SHOTS) await page.screenshot({caret:"initial",path:path.join(process.env.SHOTS,"notepad.png")});

  // Play continues beside the open notes, and typing there never reaches the game.
  await page.fill("#line","look");
  await page.press("#line","Enter");
  for (let i=0; i<100 && !received.includes("look"); i++) await pause(20);
  assert.match(received,/look/);
  assert.doesNotMatch(received,/mat/);

  const before = await page.locator("#notepad").boundingBox();
  await page.mouse.move(before.x+60,before.y+15);
  await page.mouse.down();
  await page.mouse.move(before.x-140,before.y+115,{steps:4});
  await page.mouse.up();
  const after = await page.locator("#notepad").boundingBox();
  assert.ok(Math.abs(after.x-before.x+200)<2 && Math.abs(after.y-before.y-100)<2,"drag the notepad by its heading");

  // Escape saves the last words without waiting for the pause.
  await page.focus("#notepad-text");
  await page.keyboard.press("Control+End");
  await page.keyboard.type("\nTurn left");
  await page.keyboard.press("Escape");
  await page.waitForSelector("#notepad",{state:"hidden"});
  assert.equal(fs.readFileSync(notes,"utf8"),"Key is under the mat\nTurn left");
  await page.waitForSelector("#line:focus");
  await page.keyboard.press("Alt+n");
  await page.waitForSelector("#notepad-text:focus:not([readonly])");
  assert.equal(await page.inputValue("#notepad-text"),"Key is under the mat\nTurn left");

  // A second window saves first. The first keeps its own text and says why.
  const other = await visit();
  await other.keyboard.press("Alt+n");
  await other.waitForSelector("#notepad-text:focus:not([readonly])");
  await other.fill("#notepad-text","Second window");
  await status(other,"Saved");
  await page.fill("#notepad-text","First window");
  await status(page,"another window");
  assert.equal(await page.inputValue("#notepad-text"),"First window");
  assert.equal(fs.readFileSync(notes,"utf8"),"Second window");
  page.once("dialog",dialog => dialog.dismiss());
  await page.click("#notepad-close");
  await pause(200);
  assert.ok(await page.isVisible("#notepad"),"keep unsaved notes open");

  // Leaving sends the last words at once, in a request that outlives the page.
  const leaving = await other.evaluate(() => {
    const send = window.fetch, sent = [];
    window.fetch = (url,options) => { sent.push({url,keepalive:options.keepalive,text:JSON.parse(options.body).text}); return new Promise(() => {}); };
    document.getElementById("notepad-text").value = "Unsent words";
    window.dispatchEvent(new Event("pagehide"));
    window.fetch = send;
    return sent;
  });
  assert.deepEqual(leaving,[{url:"/notepad",keepalive:true,text:"Unsent words"}]);

  // Closing the page right after typing still saves.
  await other.fill("#notepad-text","Written at the last moment");
  await other.close({runBeforeUnload:true});
  for (let i=0; i<100 && fs.readFileSync(notes,"utf8")!=="Written at the last moment"; i++) await pause(30);
  assert.equal(fs.readFileSync(notes,"utf8"),"Written at the last moment");
  console.log("Notepad: PASS");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true,force:true});
}
