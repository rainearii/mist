// A sent command can be read on a light console, and keeps the colors a player picked. The dark console stays as it was.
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
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-sent-"));
const server = net.createServer();
server.listen(0,"127.0.0.1");
await once(server,"listening");
async function look(script,check) {
  const file = path.join(home,"script.lua");
  fs.writeFileSync(file,script);
  const peer = once(server,"connection");
  let words = "";
  const child = spawn(client,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home,"--script",file],{stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk => words += chunk);
  try {
    const [socket] = await peer;
    socket.resume();
    for (let i=0; i<200 && !/Console: \S+/.test(words); i++) await pause(50);
    const page = await browser.newPage({colorScheme:"light"});
    page.setDefaultTimeout(5000);
    await page.goto(words.match(/Console: (\S+)/)[1]);
    await page.fill("#line","flee");
    await page.press("#line","Enter");
    const sent = page.locator("#log span",{hasText:/^flee$/}).first();
    await sent.waitFor();
    await check(page,() => sent.evaluate(node => { const {color,backgroundColor} = getComputedStyle(node); return color+" on "+backgroundColor; }));
    await page.close();
  } finally { child.kill(); }
}
const light = "rgb(107, 91, 0) on rgba(0, 0, 0, 0)", dark = "rgb(113, 113, 0) on rgb(0, 0, 0)";
try {
  await look("",async (page,colors) => {
    assert.equal(await colors(),light);
    // The line that is already there follows the theme.
    await page.emulateMedia({colorScheme:"dark"});
    await page.waitForFunction(() => document.documentElement.dataset.theme === "dark");
    assert.equal(await colors(),dark);
    await page.emulateMedia({colorScheme:"light"});
    await page.waitForFunction(() => document.documentElement.dataset.theme === "light");
    assert.equal(await colors(),light);
    // A color vision correction starts from the same colors.
    await page.evaluate(() => document.getElementById("display-open").click());
    await page.click("#pref-appearance");
    await page.selectOption("#display select[name=colorVision]","deutan");
    await page.click("#display-apply");
    await page.waitForFunction(() => document.documentElement.dataset.colorVision === "deutan");
    const [r,g,b,...ground] = (await colors()).match(/[\d.]+/g).map(Number);
    assert.deepEqual(ground,[0,0,0,0]);
    const [x,y,z] = [r,g,b].map(v => (v/255) ** 2.2);
    assert.ok(1.05/(x*.2126+y*.7152+z*.0722+.05) >= 4.5,`corrected color ${r},${g},${b}`);
  });
  await look("setCommandForegroundColor(200,0,0) setCommandBackgroundColor(0,0,90)",async (page,colors) =>
    assert.equal(await colors(),"rgb(200, 0, 0) on rgb(0, 0, 90)"));
} finally {
  await browser.close();
  server.close();
  fs.rmSync(home,{recursive:true,force:true});
}
process.exit();
