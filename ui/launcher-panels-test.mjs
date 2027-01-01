// Every page and dialog of the connection manager in both themes, with the parts that show only now and then:
// readable text, no part in the other theme's colors, dialogs inside the window.
// SHOTS=<folder> keeps pictures. Words after the name choose views by how their names start.
import assert from "node:assert/strict";
import path from "node:path";
import { chromium } from "playwright-core";
import { readability, offTheme } from "./readability.mjs";

const tab = (name,...first) => [name,async page => { for (const id of [...first,name]) await page.evaluate(id => document.getElementById(id).click(),id); },
  "#"+(name === "tab-connection" ? "panel-connection" : name.replace("tab-","panel-"))];
const dialogs = ["key","logs","map","script","snapshot","copy","world","preset"];
const views = [
  ["games",async () => {},"#profiles"],
  tab("tab-connection"),
  ...["session","scripts","map","replay"].map(name => tab("tab-"+name,"options")),
  ...dialogs.map(name => ["dialog "+name,page => page.evaluate(id => document.getElementById(id).showModal(),name+"-dialog"),`#${name}-dialog`])
];
const only = process.argv.slice(2);
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
const faults = [];
try {
  const grounds = {dark:new Set(),light:new Set()};
  await Promise.all(["dark","light"].map(async theme => {
    const page = await browser.newPage({viewport:{width:880,height:710},colorScheme:theme});
    page.setDefaultTimeout(4000);
    page.on("pageerror",error => faults.push(`${theme} error in the page: ${error.message}`));
    await page.addInitScript(() => {
      window.__TAURI_INTERNALS__ = {invoke:async name => {
        if (name === "profiles") return ["Alpha","Beta"].map(name => ({name,host:"game.example",port:4000,transport:"tls",user:"",subsystem:"",
          reconnect:false,map:"",room:null,packages:"",assets:"",automation:""}));
        if (name === "sessions") return {};
        if (name === "saved_login") return {supported:false,name:null};
        if (name === "encodings") return [];
        return null;
      }};
    });
    for (const [name,open,selector] of views) {
      if (only.length && !only.some(word => name.startsWith(word))) continue;
      await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
      await page.locator("#list button",{hasText:"Beta"}).waitFor();
      await page.waitForFunction(want => document.documentElement.dataset.theme === want,theme);
      await open(page);
      const view = page.locator(selector);
      await view.waitFor({state:"visible"});
      if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,`launcher-${name.replaceAll(" ","-")}-${theme}.png`)});
      if (name.startsWith("dialog")) grounds[theme].add(await view.evaluate(node => getComputedStyle(node).backgroundColor));
      const box = await view.boundingBox();
      if (name.startsWith("dialog") && (box.x < 0 || box.y < 0 || box.x+box.width > 880 || box.y+box.height > 710)) faults.push(`${theme} ${name}: reaches out of the window`);
      // The parts that wait for something, with words in the lines that a script fills.
      await view.evaluate(root => {
        for (const part of root.querySelectorAll("[hidden]")) if (part.id !== "panel-find") part.hidden = false;
        for (const part of root.querySelectorAll("details")) part.open = true;
        for (const part of root.querySelectorAll("p:empty,strong:empty,output:empty,[role=status]:empty")) part.textContent = "Example text";
      });
      await page.waitForTimeout(150);
      if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,`launcher-${name.replaceAll(" ","-")}-all-${theme}.png`)});
      for (const [text,ratio] of await view.evaluate(readability,true)) if (ratio < 4.5) faults.push(`${theme} ${name}: ${JSON.stringify(text.slice(0,40))} ${ratio}`);
      const odd = await view.evaluate(offTheme,{theme});
      if (odd.length) faults.push(`${theme} ${name}: not of the theme: ${odd.join(", ")}`);
    }
  }));
  // One Escape closes one thing: the dialog, not the list of games below it in a narrow window.
  const page = await browser.newPage({viewport:{width:600,height:710}});
  await page.addInitScript(() => {
    window.__TAURI_INTERNALS__ = {invoke:async name => name === "profiles" || name === "encodings" ? [] : name === "sessions" ? {} :
      name === "saved_login" ? {supported:false,name:null} : null};
  });
  await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
  await page.click("#profiles-toggle");
  await page.evaluate(() => { document.getElementById("more-games").open = true; document.getElementById("world-import").click(); });
  await page.waitForSelector("#world-dialog[open]");
  const list = () => page.getAttribute("#profiles-toggle","aria-expanded");
  await page.keyboard.press("Escape");
  await page.waitForSelector("#world-dialog:not([open])",{state:"attached"});
  if (await list() !== "true") faults.push("Escape in a dialog also closes the list of games");
  await page.keyboard.press("Escape");
  if (await list() !== "false") faults.push("Escape leaves the list of games open");
  for (const [theme,colors] of Object.entries(grounds)) if (colors.size > 1) faults.push(`${theme}: dialogs differ: ${[...colors].join(" ")}`);
} finally { await browser.close(); }
assert.deepEqual(faults,[]);
console.log("Connection manager in both themes: PASS");
