// Every menu, dialog and panel of the client opens, follows the theme, can be read, and closes.
// Set SHOTS to a folder for a picture of each in both themes, and SURVEY to list faults without failing.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";
import { chromium } from "playwright-core";
import { readability, offTheme } from "./readability.mjs";

const client = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-panels-"));
const script = path.join(home,"world.lua");
fs.writeFileSync(script,`
addAreaName("Town")
for i=1,4 do addRoom(i) setRoomArea(i,1) setRoomName(i,"Street "..i) setRoomCoordinates(i,i*2,0,0) end
for i=1,3 do setExit(i,i+1,"east") setExit(i+1,i,"west") end
centerview(2)
tempTrigger("dragon",[[send("flee")]])
hunger = 12
friends = {"Mara","Tom"}
setClipboardText("Example")
mistOpenText("heal.lua","if hp < 20 then -- low\\n  send('drink')\\nend",function() return false,"Line 2: missing end" end)
`);
// Name, how it opens, what it is. A name with a dash is a part of the panel before it.
const click = id => page => page.evaluate(id => document.getElementById(id).click(),id);
const map = page => page.evaluate(() => { if (document.getElementById("side").hidden) document.getElementById("show-map").click(); });
const panels = [
  ...["games","tools","log","options","window","help","about"].map(name =>
    ["menu "+name,page => page.click(`#${name}-menu summary`),`#${name}-menu>div`]),
  ["output review",click("review-output"),"#console-review"],
  ["output review search",async page => { await click("review-output")(page); await page.keyboard.press("Control+f"); await page.keyboard.press("Enter"); },"#console-review"],
  ["find an action",click("palette-open"),"#palette"],
  ...["triggers","aliases","timers","scripts","keys"].map(kind => ["editor "+kind,async page => {
    await click("automation-"+kind)(page); await page.click("#ae-add"); },"#automation-editor"]),
  ["editor buttons",async page => { await click("automation-triggers")(page); await page.click("#ae-show-buttons"); await page.click("#ae-add"); },"#automation-editor"],
  ["editor closing",async page => { await click("automation-aliases")(page); await page.click("#ae-add"); await page.keyboard.press("Escape"); },"#automation-editor"],
  ["variables",click("variables-open"),"#variables"],
  ["variables one",async page => { await click("variables-open")(page); await page.getByText("hunger",{exact:true}).click(); },"#variables"],
  ["highlights",click("highlights-open"),"#highlights"],
  ["highlights rule",async page => { await click("highlights-open")(page); await page.getByRole("button",{name:"+ Rule"}).click(); },"#highlights"],
  ["packages",click("package-manager-open"),"#package-manager"],
  ["packages updates",async page => { await click("package-manager-open")(page); await page.locator("#package-manager").getByText("Updates",{exact:true}).click(); },"#package-manager"],
  ["packages choices",async page => { await click("package-manager-open")(page); await page.locator("#package-manager").getByText("Game choices",{exact:true}).click(); },"#package-manager"],
  ["make a package",async page => { await click("package-manager-open")(page); await page.click("#pm-make"); },"#package-maker"],
  ["backups",click("backups-open"),"#backups"],
  ["notepad",async page => { await click("notepad-open")(page); await page.waitForSelector("#notepad-note:not([aria-readonly=true])");
    await page.fill("#notepad-note","# Shops\n\n| Shop | Price |\n| --- | --- |\n| Herbs | 12 |\n\n- [ ] ask **Mara** about `sage`\n- [map](https://example.com)\n---\nend"); },"#notepad"],
  ["notepad formatting",async page => { await click("notepad-open")(page); await page.click("#notepad-help"); },"#notepad"],
  ["notepad find",async page => { await click("notepad-open")(page); await page.click("#notepad-find-open"); await page.fill("#notepad-find-text","er"); },"#notepad"],
  // The folders of a game need the game. These stand in for them.
  ["files",async page => { await click("files-open")(page); await page.waitForSelector("#files-text:not([readonly])"); await page.click("#files-save");
    await page.waitForSelector("#files-message:not(:empty)");
    await page.evaluate(() => {
      document.getElementById("files-middle").classList.remove("alone");
      document.getElementById("files-trouble").textContent = "door.c does not exist.";
      document.getElementById("files-list").innerHTML = '<div role="option" class="folder">rooms</div><div role="option" aria-selected="true">heal.lua</div><div role="option">rules.txt</div>';
    }); },"#files"],
  ["files find",async page => { await click("files-open")(page); await page.waitForSelector("#files-text:not([readonly])"); await page.click("#files-find-open"); await page.fill("#files-find-text","e"); },"#files"],
  ["errors",click("show-errors"),"#lua-errors"],
  ["room data",click("room-inspect"),"#room-inspector"],
  ["record",click("record"),"#record-dialog"],
  ["share",click("share"),"#sharing"],
  ...["general","appearance","input","editor","privacy","access","shortcuts","mcp","main","map","media","connection"].map(name =>
    ["preferences "+name,async page => { await click("display-open")(page); await page.click(`#pref-${name}`); },"#display"]),
  ["history",click("history"),"#recall"],
  ["multiline",click("multi-open"),"#multi"],
  ["getting started",click("help-open"),"#game-help"],
  ["connection health",click("health-open"),"#health-dialog"],
  ["tour",click("tour-open"),"#tour"],
  ["shortcuts",click("shortcuts-open"),"#shortcut-dialog"],
  ["about",click("about-open"),"#about-dialog"],
  ["emoji",click("emoji-open"),"#emoji-panel"],
  ["map",click("show-map"),"#side"],
  ["room tools",async page => { await map(page); await page.click("#open-room-tools"); },"#room-tools"],
  ["area graph",async page => { await map(page); await page.click("#open-areas"); },"#area-browser"],
  ["find in console",async page => { await click("find-open")(page); await page.keyboard.type("dragon"); },"#find-dock"],
  // These need a recording, a game or a script to open them. Only their looks are checked.
  ...["rewind","game-link","panel-placement"].map(id => ["shown "+id,page => page.evaluate(id => {
    const dialog = document.getElementById(id);
    for (const part of dialog.querySelectorAll("section[hidden]")) part.hidden = false;
    for (const part of dialog.querySelectorAll("strong:empty,b:empty,p:empty")) part.textContent = "Example text";
    dialog.showModal();
  },id),"#"+id]),
  // A game's invitation and a link need more than a script here; show their parts too.
  ["sharing",async page => {
    await page.waitForSelector("#share:not([disabled])",{state:"attached"});
    await click("share")(page);
    await page.evaluate(() => { for (const part of document.querySelectorAll("#sharing section[hidden]")) part.hidden = false; });
  },"#sharing"],
  ["atlas",async page => { await map(page); await click("atlas-open")(page); },"#atlas-dialog"]
];
// Lines of the game and the samples of its colors, and the dot before a rule.
const gameColors = new Set(["review-line","flee","Aa","a rusty key","a healing herb","●"]);
const only = process.argv.slice(2);
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
const server = net.createServer();
let child;
const faults = [];
const fault = (...words) => faults.push(words.join(" "));
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const peer = once(server,"connection");
  let diagnostic = "";
  child = spawn(client,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home,"--script",script],{stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk => diagnostic += chunk);
  const [socket] = await peer;
  for (let i=0; i<200 && !/Console: \S+/.test(diagnostic); i++) await pause(50);
  const url = diagnostic.match(/Console: (\S+)/)[1];
  socket.write("You are in a hall.\r\nThe \x1b[1;31mred dragon\x1b[0m hits you for \x1b[33m42\x1b[0m.\r\n");
  for (const theme of ["dark","light"]) {
    const page = await browser.newPage({viewport:{width:1100,height:760},colorScheme:theme});
    page.setDefaultTimeout(4000);
    page.on("dialog",box => void box.accept()); // Highlights asks before it drops a rule.
    page.on("pageerror",error => fault(theme,"error in the page:",error.message));
    for (const [name,open,selector] of panels) {
      if (only.length && !only.some(word => name.startsWith(word))) continue;
      await page.goto(url);
      try {
        await page.waitForSelector("#line:enabled");
        await page.waitForFunction(() => document.getElementById("log").textContent.includes("dragon"));
        await open(page);
        const panel = page.locator(selector);
        await panel.waitFor({state:"visible"});
        await page.mouse.move(0,759);
        await pause(250);
        if (!await panel.isVisible()) { fault(theme,name+": closed again"); continue; }
        if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,`${name.replaceAll(" ","-")}-${theme}.png`)});
        for (const [text,ratio] of await panel.evaluate(readability,true)) if (ratio < 4.5 && !gameColors.has(text)) fault(theme,name+":",JSON.stringify(text.slice(0,40)),ratio);
        const odd = await panel.evaluate(offTheme,{theme,own:"#review-line,#vision-samples"});
        if (odd.length) fault(theme,name+": not of the theme:",odd.join(", "));
        const over = await panel.evaluate(root => { const box = root.getBoundingClientRect(); return box.left < -1 || box.right > innerWidth+1 || box.top < -1 || box.bottom > innerHeight+1; });
        if (over) fault(theme,name+": reaches out of the window");
        if (!["map","find in console"].includes(name)) {
          await page.keyboard.press("Escape");
          // The editor asks before it drops a change.
          if (selector === "#automation-editor") {
            if (name === "editor closing") await page.keyboard.press("Escape");
            await page.click("#ae-accept");
            // It leaves the page just after it closes, and a new one cannot open before that.
            await page.locator(selector).waitFor({state:"detached"});
          }
          else if (await panel.isVisible()) await page.keyboard.press("Escape");
          await panel.waitFor({state:"hidden",timeout:1000}).catch(() => fault(theme,name+": Escape does not close it"));
        }
      } catch (error) { fault(theme,name+": "+error.message.split("\n").slice(0,3).join(" ")); }
    }
    await page.close();
  }
} finally {
  child?.kill();
  await browser.close();
  server.close();
  fs.rmSync(home,{recursive:true,force:true});
}
if (process.env.SURVEY) console.log(faults.join("\n"));
else assert.deepEqual(faults,[]);
process.exit();
