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
const root = fs.mkdtempSync(path.join(os.tmpdir(),"mist-tour-"));
const home = path.join(root,"profiles/First");
fs.mkdirSync(home,{recursive:true});
let child, diagnostic = "", received = "";
const server = net.createServer(s => { s.on("error",()=>{}); s.on("data",chunk => received += chunk); });
const shot = (page,name) => process.env.SHOTS && page.screenshot({path:path.join(process.env.SHOTS,name+".png")});
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
  child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home],{stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk => diagnostic += chunk);
  for (let i=0; i<400 && !diagnostic.includes("Console: "); i++) await pause(50);
  const url = diagnostic.match(/Console: (\S+)/)[1];
  const visit = async (width,height) => {
    const page = await browser.newPage({viewport:{width,height}});
    page.setDefaultTimeout(7000);
    const asked = page.waitForResponse(reply => reply.url().endsWith("/tour"));
    await page.goto(url);
    await page.waitForSelector("#line:enabled");
    const offer = await (await asked).json();
    return {page,offer};
  };
  const title = page => page.textContent("#tour-title");

  // A new player is asked once. The question leaves the command line alone.
  const {page,offer} = await visit(1000,700);
  assert.equal(offer,true);
  await page.waitForSelector("#tour:visible");
  assert.equal(await title(page),"New here?");
  await shot(page,"tour-offer");
  // Heard as well as seen: each message is there for ten seconds.
  const heard = words => page.waitForFunction(words =>
    ["announcements","urgent-announcements"].some(id => document.getElementById(id).textContent.includes(words)),words);
  await heard("New here? A short tour");
  await page.waitForSelector("#line:focus");
  await page.keyboard.type("look");
  await page.keyboard.press("Enter");
  for (let i=0; i<100 && !received.includes("look"); i++) await pause(20);
  assert.match(received,/look/);
  await page.click("text=Show me around");
  assert.equal(await title(page),"The game's text");
  await heard("The game's text. Everything");
  await page.click("#tour-end");
  await page.waitForSelector("#tour",{state:"hidden"});
  assert.equal(await page.locator(".tour-mark").count(),0);
  await page.close();

  // Every step stays on screen, beside the part it describes, on a desktop and on a phone.
  for (const [width,height] of [[1000,700],[360,640]]) {
    const {page,offer} = await visit(width,height);
    assert.equal(offer,false,"ask only once");
    assert.ok(await page.isHidden("#tour"));
    await page.click("#help-menu summary");
    await page.click("#tour-open");
    const steps = [];
    for (;;) {
      await page.waitForSelector("#tour-next:focus");
      steps.push(await title(page));
      const card = await page.locator("#tour").boundingBox(), part = await page.locator(".tour-mark").boundingBox();
      const where = `${width}px, ${steps.at(-1)}`;
      assert.ok(card.x>=0 && card.y>=0 && card.x+card.width<=width && card.y+card.height<=height,where+": off screen");
      const apart = card.x+card.width<=part.x || part.x+part.width<=card.x || card.y+card.height<=part.y || part.y+part.height<=card.y;
      assert.ok(apart || part.height>card.height,where+": covers what it describes");
      await shot(page,`tour-${width}-${steps.length}`);
      if (await page.textContent("#tour-next")==="Done") break;
      await page.keyboard.press("Enter");
    }
    assert.deepEqual(steps,["The game's text","Where you type","Map","Toolbox","Log","Options","Games","Help"]);
    await page.click("#tour-back");
    assert.equal(await title(page),"Games");
    // Play goes on beside the card.
    received = "";
    await page.fill("#line","north");
    await page.press("#line","Enter");
    for (let i=0; i<100 && !received.includes("north"); i++) await pause(20);
    assert.match(received,/north/);
    assert.ok(await page.isVisible("#tour"));
    await page.focus("#tour-next");
    await page.keyboard.press("Escape");
    await page.waitForSelector("#tour",{state:"hidden"});
    await page.waitForSelector("#line:focus");
    await page.close();
  }
  console.log("Guided tour: PASS");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(root,{recursive:true,force:true});
}
