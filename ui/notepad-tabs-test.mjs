import assert from "node:assert/strict";
import fs from "node:fs";
import { setTimeout as pause } from "node:timers/promises";
import { bar, shot, start, status, tabs, words } from "./notepad-kit.mjs";

const kit = await start();
try {
  let page = await kit.visit();
  const text = "#notepad-note", ready = "#notepad-note:focus:not([aria-readonly=true])";
  const chosen = () => page.locator("#notepad-tabs [aria-selected=true]").innerText();
  const read = name => fs.readFileSync(kit.file(name),"utf8");
  const pick = async label => {
    await page.click(`#link-menu [role=menuitem]:text-is("${label}")`);
  };
  const menu = (name,label) => page.click(`#notepad-tabs [role=tab]:text-is("${name}")`,{button:"right"}).then(() => pick(label));
  await page.keyboard.press("Alt+n");
  await page.waitForSelector(ready);
  assert.deepEqual(await tabs(page),["Notes"]);
  await page.keyboard.type("first words");

  // The new note takes its name first, then the words. The one left behind is saved.
  await page.click("#notepad-new");
  await page.waitForSelector("#notepad-tabs input:focus");
  await page.keyboard.type("Quests");
  await page.keyboard.press("Enter");
  await page.waitForSelector(ready);
  await kit.until(() => read("notes.txt") === "first words","a note is saved when its tab is left");
  const source = ["# Today","- [ ] Ask **Mara** about the key","- [x] Pay `3 gold`","1. one","2. two","","See https://example.com/a_b, or [the map](https://example.com/map).",
    "<img src=x onerror=alert(1)> [bad](javascript:alert(1))","snake_case_ and _private_name stay","```","**plain**","```"].join("\n");
  await page.fill(text,source);
  await status(page,"Saved");
  assert.equal(read("notes/1.md"),source);
  assert.deepEqual(await tabs(page),["Notes","Quests"]);

  // Built from nodes, and a ticked box changes its line only.
  const paper = page.locator(text);
  assert.equal(await paper.locator(".h1").innerText(),"Today");
  assert.equal(await paper.locator("strong").innerText(),"Mara");
  assert.equal(await paper.locator(".number").count(),2);
  assert.equal(await paper.locator("img").count(),0);
  assert.deepEqual(await paper.locator("a").evaluateAll(all => all.map(a => a.href)),["https://example.com/a_b","https://example.com/map"]);
  assert.equal(await paper.locator("em").count(),0,"underscores inside a word are no emphasis");
  assert.equal(await paper.locator(".code").innerText(),"**plain**");
  await shot(page,"notes-formatted");
  await paper.locator("input[type=checkbox]").first().click();
  await kit.until(() => read("notes/1.md") === source.replace("[ ]","[x]"),"a tick is saved in the note");

  // Find looks through the signs too, and goes round.
  await page.keyboard.press("Control+f");
  await page.waitForSelector("#notepad-find-text:focus");
  await page.keyboard.type("EXAMPLE");
  assert.equal(await page.innerText("#notepad-found"),"1 of 2");
  const marked = name => page.evaluate(name => [...CSS.highlights.get(name)].map(range => range.toString()),name);
  assert.deepEqual([await marked("note-now"),await marked("note-found")],[["example"],["example"]]);
  assert.ok(await page.isVisible("#notepad-find-text:focus"));
  await page.keyboard.press("Enter");
  assert.equal(await page.innerText("#notepad-found"),"2 of 2");
  await page.keyboard.press("Enter");
  assert.equal(await page.innerText("#notepad-found"),"1 of 2");
  await shot(page,"notes-find");
  await page.fill("#notepad-find-text","(");
  assert.equal(await page.innerText("#notepad-found"),"1 of 4","the words are no pattern");
  await page.keyboard.press("Escape");
  assert.ok(await page.isVisible("#notepad"),"the first Escape closes only Find");
  assert.equal((await marked("note-found")).length,0);
  await page.waitForSelector(ready);

  // Names, order, and the arrow keys.
  await page.click("#notepad-new");
  await page.waitForSelector("#notepad-tabs input:focus");
  await page.keyboard.type("Not this");
  await page.keyboard.press("Escape");
  await page.waitForSelector(ready);
  assert.deepEqual(await tabs(page),["Notes","Quests","Note 3"]);
  await page.dblclick('#notepad-tabs [role=tab]:text-is("Note 3")');
  await page.waitForSelector("#notepad-tabs input:focus");
  await page.keyboard.type("Shops");
  await page.click(text);
  await kit.until(async () => (await tabs(page)).at(-1) === "Shops","renamed by a click elsewhere");
  await menu("Shops","Move left");
  await kit.until(async () => (await tabs(page)).join() === "Notes,Shops,Quests","moved by the menu");
  await page.keyboard.press("ArrowRight");
  await kit.until(async () => await chosen() === "Quests","arrow to the next tab");
  await page.waitForFunction(() => document.activeElement.getAttribute("role") === "tab" && document.activeElement.textContent === "Quests");
  await page.keyboard.press("ArrowRight");
  await kit.until(async () => await chosen() === "Notes","round to the first tab");
  const from = await page.locator('#notepad-tabs [role=tab]:text-is("Quests")').boundingBox();
  await page.mouse.move(from.x+20,from.y+10);
  await page.mouse.down();
  await page.mouse.move(from.x-260,from.y+10,{steps:5});
  await page.mouse.up();
  await kit.until(async () => (await tabs(page)).join() === "Quests,Notes,Shops","moved by dragging");
  assert.deepEqual(JSON.parse(read("notes/list.json")).notes.map(n => n.name),["Quests","Notes","Shops"]);

  // Files, out and in.
  const [saved] = await Promise.all([page.waitForEvent("download"),menu("Quests","Save as a file (.md)…")]);
  assert.equal(saved.suggestedFilename(),"Quests.md");
  assert.equal(fs.readFileSync(await saved.path(),"utf8"),source.replace("[ ]","[x]"));
  // On a phone the keyboard folds away as the menu opens, and the window gets taller.
  const {width,height} = page.viewportSize(), open = () => page.locator("[role=menuitem]").count();
  await page.setViewportSize({width,height:height-200});
  await page.click('#notepad-tabs [role=tab]:text-is("Quests")',{button:"right"});
  await page.waitForSelector("[role=menuitem]");
  await page.setViewportSize({width,height});
  await page.waitForTimeout(300);
  assert.ok(await open(),"the menu closed with the keyboard");
  await page.setViewportSize({width:width-50,height});
  await page.waitForFunction(() => !document.querySelector("[role=menuitem]"));
  await page.setViewportSize({width,height});
  // The Android app takes the file itself.
  await page.evaluate(() => { window.MistAndroid = {saveFile:(...all) => window.handed = all}; });
  await menu("Quests","Save as a file (.md)…");
  await page.waitForFunction(() => window.handed);
  const handed = await page.evaluate(() => { delete window.MistAndroid; return window.handed; });
  assert.deepEqual([handed[0],handed[1],Buffer.from(handed[2],"base64").toString()],["Quests.md","text/markdown",source.replace("[ ]","[x]")]);
  const choose = async (name,data) => {
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"),menu("Quests","New note from a file…")]);
    await chooser.setFiles({name,mimeType:"text/markdown",buffer:Buffer.from(data)});
  };
  await choose("bad.md",[0xff,0xfe,0x00]);
  await status(page,"not plain text");
  await bar(page,288);
  await bar(page,560);
  await choose("Herb list.md","sage\r\nmint");
  await page.waitForSelector("#notepad-tabs input:focus");
  assert.equal(await page.inputValue("#notepad-tabs input"),"Herb list");
  await page.keyboard.press("Enter");
  await page.waitForSelector(ready);
  assert.equal(await words(page),"sage\nmint");
  await pause(3500);
  assert.equal(read("notes/3.md"),"sage\r\nmint","opening a file is not an edit");

  // A deleted note comes back whole.
  await menu("Herb list","Delete note");
  await status(page,"deleted");
  assert.deepEqual(await tabs(page),["Quests","Notes","Shops"]);
  assert.ok(!fs.existsSync(kit.file("notes/3.md")));
  await page.waitForSelector("#notepad-back:focus");
  await page.keyboard.press("Enter");
  await kit.until(async () => (await tabs(page)).join() === "Quests,Notes,Shops,Herb list","brought back");
  assert.equal(read("notes/3.md"),"sage\r\nmint");
  assert.ok(!await page.isVisible("#notepad-back"));

  // The menu key does the same as the right button.
  await page.focus("#notepad-tabs [aria-selected=true]");
  await page.keyboard.press("ContextMenu");
  await page.waitForSelector("#link-menu [role=menuitem]:focus");
  await page.keyboard.press("Escape");
  assert.ok(await page.isVisible("#notepad"));

  // Leaving sends every note with unsaved words, each once.
  await page.fill(text,"sage only");
  await status(page,"Saved");
  await page.fill(text,"last words");
  const leaving = await page.evaluate(() => {
    const sent = [], send = window.fetch;
    window.fetch = (_,options) => { sent.push(JSON.parse(options.body)); return new Promise(() => {}); };
    dispatchEvent(new Event("pagehide"));
    window.fetch = send;
    return sent.map(one => [one.do,one.id,one.text]);
  });
  assert.deepEqual(leaving,[["save","notes/3.md","last words"]]);
  await page.close();

  // Everything is there again after a reload.
  page = await kit.visit();
  await page.keyboard.press("Alt+n");
  await page.waitForSelector(ready);
  assert.deepEqual(await tabs(page),["Quests","Notes","Shops","Herb list"]);
  assert.equal(kit.received,"","nothing of this reached the game");
  assert.deepEqual(kit.errors,[]);
  console.log("Notepad tabs: PASS");
} finally {
  await kit.end();
}
