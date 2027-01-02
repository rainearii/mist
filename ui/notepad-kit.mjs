// Starts a client with the notepad open, for the notepad tests.
import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
import { once } from "node:events";
import assert from "node:assert/strict";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";

/** `game` gets each connection, for a test where the game itself answers. */
export async function start(lua, size = {width:1000,height:700}, game = () => {}, more = []) {
  const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-notes-"));
  const kit = {home,received:"",file:name => path.join(home,name)};
  const server = net.createServer(s => {
    kit.socket = s;
    s.on("error",() => {});
    s.on("data",chunk => kit.received += chunk);
    game(s);
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
  const options = ["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home,...more];
  if (lua) {
    fs.writeFileSync(kit.file("test.lua"),lua);
    options.push("--script",kit.file("test.lua"));
  }
  let diagnostic = "";
  const child = spawn(binary,options,{stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk => diagnostic += chunk);
  for (let i=0; i<400 && !diagnostic.includes("Console: "); i++) await pause(50);
  if (!diagnostic.includes("Console: ")) throw Error(diagnostic);
  kit.url = diagnostic.match(/Console: (\S+)/)[1];
  const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
  const context = await browser.newContext({viewport:size,acceptDownloads:true,permissions:["clipboard-read","clipboard-write"]});
  // For seeing a test fail: another notepad.js, without a new build.
  if (process.env.EDITOR_JS) await context.route("**/note-editor.js",route => route.fulfill({path:process.env.EDITOR_JS,contentType:"text/javascript"}));
  if (process.env.NOTEPAD_JS) await context.route("**/notepad.js",route => route.fulfill({path:process.env.NOTEPAD_JS,contentType:"text/javascript"}));
  for (const name of ["files","paper","widgets"]) {
    const other = process.env[name.toUpperCase()+"_JS"];
    if (other) await context.route(`**/${name}.js`,route => route.fulfill({path:other,contentType:"text/javascript"}));
  }
  if (process.env.AUTOMATION_JS) await context.route("**/automation.js",route => route.fulfill({path:process.env.AUTOMATION_JS,contentType:"text/javascript"}));
  kit.visit = async before => {
    const page = await context.newPage();
    if (before) await page.addInitScript(before);
    page.setDefaultTimeout(7000);
    kit.errors = [];
    page.on("pageerror",error => kit.errors.push(error));
    await page.goto(kit.url);
    await page.waitForSelector("#line:enabled");
    return page;
  };
  kit.until = async (check,what) => {
    for (let i=0; i<150; i++) {
      if (await check()) return;
      await pause(30);
    }
    throw Error("Never: "+what);
  };
  kit.end = async () => {
    child.kill();
    server.close();
    await browser.close();
    fs.rmSync(home,{recursive:true,force:true});
  };
  return kit;
}
/** The helpers for one window: "notepad" or "files". */
export const windowed = name => ({
  status:(page,text) => page.waitForFunction(([name,text]) =>
    ["status","message"].some(id => document.getElementById(name+"-"+id).textContent.includes(text)),[name,text]),
  tabs:page => page.locator(`#${name}-tabs [role=tab]`).evaluateAll(all => all.map(tab =>
    tab.querySelector(".shut") ? tab.children[0].textContent+tab.children[1].textContent : tab.innerText)),
  /** Sets the width of the window, and checks that everything in its one bar can be reached. */
  async bar(page,width) {
    await page.evaluate(([name,width]) => { document.getElementById(name).style.width = width+"px"; },[name,width]);
    const bad = await page.evaluate(name => {
      const head = document.getElementById(name+"-head"), box = head.getBoundingClientRect();
      return [...head.querySelectorAll(`#${name}-tabs,button:not([role=tab])`)].filter(b => b.checkVisibility()).filter(button => {
        const at = button.getBoundingClientRect(), x = at.left+at.width/2, y = at.top+at.height/2;
        return at.left < box.left || at.right > box.right || at.top < box.top || at.bottom > box.bottom+1 || at.width < 20 ||
          !(button.contains(document.elementFromPoint(x,y)));
      }).map(button => button.id).concat(box.height > 50 ? ["height "+box.height] : []);
    },name);
    assert.deepEqual(bad,[],"out of reach at "+width);
    await page.waitForFunction(name => {
      const row = document.getElementById(name+"-tabs"), open = row.querySelector("[aria-selected=true]");
      return !open || Math.abs(open.offsetLeft-row.scrollLeft) < 2 || open.offsetLeft >= row.scrollLeft && open.offsetLeft+open.offsetWidth <= row.scrollLeft+row.clientWidth+1;
    },name,{timeout:2000}).catch(() => assert.fail("the open tab is not in sight at "+width));
    const gap = await page.evaluate(name => document.getElementById(name+"-close").getBoundingClientRect().left -
      document.getElementById(name+"-acts").getBoundingClientRect().right,name);
    assert.ok(gap < 8,"the buttons stand together on the right at "+width);
  },
});
export const {status,tabs,bar} = windowed("notepad");
/** The words of the open note, signs included. */
export const words = page => page.locator("#notepad-note").evaluate(note => [...note.children].map(row => row.textContent).join("\n"));
export const shot = (page,name) => process.env.SHOTS && page.screenshot({path:path.join(process.env.SHOTS,name+".png")});
