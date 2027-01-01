// Output review shows its line in the console's colors, in both themes and after a change of theme.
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
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-review-"));
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
const server = net.createServer();
let child;
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const peer = once(server,"connection");
  let diagnostic = "";
  child = spawn(client,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home],{stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk => diagnostic += chunk);
  const [socket] = await peer;
  for (let i=0; i<200 && !/Console: \S+/.test(diagnostic); i++) await pause(50);
  const page = await browser.newPage({viewport:{width:1000,height:700},colorScheme:"dark"});
  page.setDefaultTimeout(5000);
  await page.goto(diagnostic.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  socket.write("The \x1b[1;31mred dragon\x1b[0m hits you for \x1b[33m42\x1b[0m. \x1b[44mBlue\x1b[0m \x1b[37mwhite\x1b[0m\r\n");
  await page.waitForFunction(() => document.getElementById("log").textContent.includes("dragon"));
  const seen = [];
  for (const colorScheme of ["dark","light","dark"]) {
    await page.emulateMedia({colorScheme});
    await page.waitForFunction(theme => document.documentElement.dataset.theme === theme,colorScheme);
    await page.evaluate(() => document.getElementById("review-output").click());
    // The console's rows can be drawn a moment after the theme changes.
    let looks;
    for (let i=0; i<40; i++) {
      looks = await page.evaluate(() => {
        const look = node => { const css = getComputedStyle(node); return [node.textContent,css.color,css.backgroundColor,css.fontWeight]; };
        const row = [...document.querySelectorAll("#log>div")].find(line => line.textContent.includes("dragon"));
        const box = document.getElementById("review-line");
        return [[box,...box.children].map(look),[document.getElementById("log"),...row.children].map(look)].map(list => list.map((item,i) => i ? item : item.slice(1,3)));
      });
      if (JSON.stringify(looks[0]) === JSON.stringify(looks[1])) break;
      await pause(50);
    }
    assert.deepEqual(looks[0],looks[1],colorScheme);
    seen.push(JSON.stringify(looks[0]));
    await page.keyboard.press("Escape");
  }
  assert.notEqual(seen[0],seen[1]);
  assert.equal(seen[0],seen[2]);
} finally {
  child?.kill();
  await browser.close();
  server.close();
  fs.rmSync(home,{recursive:true,force:true});
}
process.exit();
