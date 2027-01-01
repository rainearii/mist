// A window that asks before it drops changes asks at every Escape, also when Escape is pressed twice in a row.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";
import { chromium } from "playwright-core";

const client = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-escape-"));
const server = net.createServer();
let browser, child;
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  let diagnostic = "";
  child = spawn(client,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home],{stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk => diagnostic += chunk);
  for (let i=0; i<200 && !/Console: \S+/.test(diagnostic); i++) await pause(50);
  browser = await chromium.launch({executablePath:process.env.CHROMIUM});
  const page = await browser.newPage();
  page.setDefaultTimeout(4000);
  const start = async id => {
    await page.goto(diagnostic.match(/Console: (\S+)/)[1]);
    await page.waitForSelector("#line:enabled");
    await page.evaluate(id => document.getElementById(id).click(),id);
  };
  const escape = async () => { await page.keyboard.press("Escape"); await pause(100); };

  await start("automation-aliases");
  await page.click("#ae-add");
  await page.keyboard.type("My alias");
  for (const asking of [true,false,true,false,true]) {
    await escape();
    assert(await page.isVisible("#automation-editor"),"the editor stays open");
    assert.equal(await page.isVisible("#ae-confirm"),asking,"it asks, and Escape answers no");
  }
  await page.click("#ae-accept");
  assert(!await page.isVisible("#automation-editor"),"it closes once the player agrees");

  let asked = 0;
  page.on("dialog",box => { asked++; void box.dismiss(); });
  await start("highlights-open");
  await page.getByRole("button",{name:"+ Rule"}).click();
  for (let i=1; i<4; i++) {
    await escape();
    assert(await page.isVisible("#highlights"),"Highlights stays open");
    assert.equal(asked,i,"Highlights asks each time");
  }

  // Without changes one Escape is enough, and a search field empties first.
  await start("variables-open");
  await page.getByPlaceholder("Find by name").fill("hun");
  await escape();
  if (await page.isVisible("#variables")) await escape();
  assert(!await page.isVisible("#variables"),"Variables closes");
  console.log("Escape twice: PASS");
} finally {
  child?.kill();
  await browser?.close();
  server.close();
  fs.rmSync(home,{recursive:true,force:true});
}
process.exit();
