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
const root = fs.mkdtempSync(path.join(os.tmpdir(),"mist-window-"));
const profiles = path.join(root,"profiles");
const home = path.join(profiles,"Sailor");
const other = path.join(profiles,"Smith");
for (const folder of [home,other]) fs.mkdirSync(folder,{recursive:true});
const server = net.createServer(s => { s.on("error",()=>{}); s.resume(); });
const running = [];
const start = async (folder,prepare) => {
  const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
  const child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser",
    "--profile",path.basename(folder),"--home",folder],{stdio:["ignore","ignore","pipe"]});
  running.push(child);
  let text = "";
  child.stderr.on("data",chunk => text += chunk);
  for (let i=0; i<400 && !text.includes("Console: "); i++) await pause(50);
  const page = await browser.newPage({viewport:{width:1050,height:800}});
  page.setDefaultTimeout(7000);
  if (prepare) await page.addInitScript(prepare);
  await page.goto(text.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  return page;
};
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const plain = await start(home);
  // In a browser there is no window to control.
  assert.equal(await plain.locator("#on-top").getAttribute("hidden"),"");
  assert.equal(await plain.locator("#tabs-open").getAttribute("hidden"),"");
  for (const id of ["#connections-open","#tab-move"]) assert.equal(await plain.locator(id).getAttribute("hidden"),"");
  await plain.keyboard.press("Alt+P");
  await plain.click("#pref-general");
  assert.equal(await plain.locator("#tab-options").isVisible(),false);
  assert.equal(await plain.locator('[name="notifications"]').isVisible(),true);
  assert.equal(await plain.evaluate(() => document.documentElement.dataset.pane),undefined);

  const page = await start(other,() => {
    window.mistWindow = {onTop:false,pane:""};
    window.asked = [];
    window.open = (...args) => { window.asked.push(args); return null; };
  });
  const button = page.locator("#on-top");
  const tell = state => page.evaluate(now => {
    window.mistWindow = now;
    window.dispatchEvent(new Event("mist-window"));
  },state);
  const press = async () => {
    await page.click("#window-menu summary");
    await button.click();
    return page.evaluate(() => asked.splice(0));
  };
  assert.deepEqual(await press(),[["about:blank#mist-OnTop","_blank"]]);
  // Only the app's answer changes the button.
  assert.equal(await button.getAttribute("aria-pressed"),"false");
  await tell({onTop:true,pane:""});
  assert.equal(await button.getAttribute("aria-pressed"),"true");
  assert.deepEqual(await press(),[["about:blank#mist-NotOnTop","_blank"]]);

  // A window without tabs has no connection manager. The other needs another window, too.
  const entries = () => page.evaluate(() => ["connections-open","tab-move"].map(id => !document.getElementById(id).hidden));
  assert.deepEqual(await entries(),[false,false]);
  await tell({onTop:false,pane:"",windows:true,tabs:0,manager:true,others:false});
  assert.deepEqual(await entries(),[true,false]);
  await tell({onTop:false,pane:"",windows:true,tabs:0,manager:true,others:true});
  assert.deepEqual(await entries(),[true,true]);
  await page.evaluate(() => asked.splice(0));
  await page.click("#games-menu summary");
  await page.click("#connections-open");
  await page.click("#window-menu summary");
  await page.click("#tab-move");
  assert.ok(await page.evaluate(() => document.activeElement.id === "line"));
  assert.deepEqual(await page.evaluate(() => asked.splice(0)),
    [["about:blank#mist-Connections","_blank"],["about:blank#mist-MoveTab","_blank"]]);
  await tell({onTop:false,pane:""});

  // The connection manager reads this choice; it is only written when it is off.
  const own = page.locator('[name="openInTab"]');
  const choose = async (from,to) => {
    await page.click("#window-menu summary");
    await page.click("#tabs-open");
    assert.ok(await own.evaluate(field => field === document.activeElement));
    assert.equal(await own.isChecked(),from);
    await own.setChecked(to);
    await page.click("#display-save");
    await page.waitForFunction(() => !document.getElementById("display").open);
    return JSON.parse(fs.readFileSync(path.join(other,"display.json"),"utf8")).interface.openInTab;
  };
  assert.equal(await choose(true,false),false);
  assert.equal(await choose(false,true),undefined);
  await page.evaluate(() => asked.splice(0));

  const border = () => page.evaluate(() => {
    const style = getComputedStyle(document.documentElement,"::after");
    return style.content === "none" ? "" : style.borderTopWidth + " " + style.pointerEvents;
  });
  assert.equal(await border(),"");
  await tell({onTop:false,pane:"active"});
  assert.equal(await border(),"2px none");
  await tell({onTop:false,pane:"other"});
  assert.equal(await border(),"1px none");
  await tell({onTop:false,pane:""});
  assert.equal(await border(),"");

  // Room for the profile tabs: what the app was last told, and where the room is.
  const news = async () => { await pause(150); return page.evaluate(() => asked.splice(0).map(([address]) => address)); };
  const place = selector => page.locator(selector).boundingBox();
  assert.equal(await page.locator("#tab-gap").isVisible(),false);
  assert.deepEqual(await news(),[]);
  const noted = await page.evaluate(() => getComputedStyle(document.getElementById("notifications")).top);
  await tell({onTop:false,pane:"",tabs:36});
  const under = async () => { const bar = await place("#toolbar"); return Math.round(bar.y+bar.height); };
  const room = await place("#tab-gap");
  assert.deepEqual([Math.round(room.y),room.height],[await under(),36]);
  assert.deepEqual(await news(),[`about:blank#mist-Tabs-${await under()}`]);
  assert.equal(await page.evaluate(() => getComputedStyle(document.getElementById("notifications")).top),parseFloat(noted)+36+"px");
  // Nothing new, nothing said; but the app may ask again.
  await page.evaluate(() => { document.body.classList.add("nothing"); });
  assert.deepEqual(await news(),[]);
  await tell({onTop:false,pane:"",tabs:36});
  assert.deepEqual(await news(),[`about:blank#mist-Tabs-${await under()}`]);
  // An open menu is cut out of the tabs, and only while it is open.
  await page.click("#window-menu summary");
  const menu = await place("#window-menu > div");
  assert.deepEqual(await news(),[`about:blank#mist-Tabs-${await under()}-${Math.floor(menu.x)}.0.${Math.ceil(menu.x+menu.width)-Math.floor(menu.x)}.36`]);
  await page.click("#window-menu summary");
  assert.deepEqual(await news(),[`about:blank#mist-Tabs-${await under()}`]);
  // A toolbar of another height moves them, also when only its style changes.
  const before = await under();
  await page.evaluate(() => { document.getElementById("toolbar").style.paddingBottom = "30px"; });
  const [moved,...rest] = await news();
  assert.deepEqual([moved,rest],[`about:blank#mist-Tabs-${await under()}`,[]]);
  assert.ok(await under() > before);
  await tell({onTop:false,pane:"",tabs:0});
  assert.equal(await page.locator("#tab-gap").isVisible(),false);
  await page.evaluate(() => { document.getElementById("toolbar").style.paddingBottom = ""; });
  assert.deepEqual(await news(),[]);
  assert.equal(await page.evaluate(() => getComputedStyle(document.getElementById("notifications")).top),noted);
} finally {
  for (const child of running) child.kill();
  server.close();
  await browser.close();
  fs.rmSync(root,{recursive:true,force:true});
}
