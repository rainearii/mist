import assert from "node:assert/strict";
import fs from "node:fs";
import { start, windowed } from "./notepad-kit.mjs";
import { files, play } from "../tools/edit-game.mjs";

// Words that are not saved: what happens to them when the page starts again, when two pages show the
// same file, and when the game answers late.
const { status, tabs } = windowed("files");
const all = files(), log = [], text = "#files-text", door = "/hall/door.lua", hello = "/hall/greeting.txt";
let now, dead = false;
const kit = await start("",undefined,socket => {
  now = play(socket,all,(name,body) => log.push([name,body]));
});
try {
  const dialogs = [];
  let answers = [];
  const visit = async () => {
    const page = await kit.visit();
    page.on("dialog",dialog => {
      dialogs.push(dialog.message());
      // The browser's own question before the page goes.
      if (dialog.type() === "beforeunload") { dialogs.pop(); return void dialog.accept(); }
      const yes = answers.shift();
      void (yes ? dialog.accept() : dialog.dismiss());
    });
    return page;
  };
  const expect = async (words,...yes) => { dialogs.length = 0; answers = yes; await words(); };
  const command = async (page,line) => { await page.fill("#line",line); await page.press("#line","Enter"); };
  const ready = (page,value) => page.waitForFunction(value => {
    const text = document.getElementById("files-text");
    return text.value === value && !text.closest("[hidden]");
  },value);
  const again = async page => {
    await page.goto("about:blank");
    await page.goto(kit.url);
    await page.waitForSelector("#line:enabled");
  };
  const show = async page => {
    if (await page.isVisible("#files")) return;
    await page.click("#tools-menu summary");
    await page.click("#files-open");
  };
  const pick = (page,name) => page.click(`#files-tabs [role=tab]:has-text("${name}")`);
  const saves = () => log.filter(([name]) => name === "Client.Edit.Save").map(([,body]) => body);

  const page = await visit();
  await kit.until(() => log.some(([name]) => name === "Core.Supports.Set"),"announced");
  await command(page,"edit "+hello);
  await ready(page,all.get(hello).text);
  await expect(async () => {
    await page.fill(text,"hello 1");
    await page.click("#files-save");
    await kit.until(() => all.get(hello).text === "hello 1","saved");
  },true);

  // Two reloads, and the tab is never looked at in between.
  await page.fill(text,"hello mine");
  await command(page,"edit "+door);
  await ready(page,all.get(door).text);
  await page.fill(text,"door mine");
  await again(page);
  await page.waitForFunction(() => /Files/.test(document.getElementById("notice").textContent));
  await again(page);
  await show(page);
  await pick(page,"door.lua");
  await ready(page,"door mine");
  await status(page,"Not saved");
  // Meanwhile somebody changes the other file and it opens again: the kept words ask before they replace it.
  await again(page);
  all.get(hello).text = "hello theirs";
  now.edit(hello);
  await page.waitForTimeout(200);
  await again(page);
  await show(page);
  await pick(page,"greeting.txt");
  await ready(page,"hello mine");
  await status(page,"has changed on the game");
  await expect(() => page.click("#files-save"),false);
  assert.match(dialogs[0],/newer one/);
  assert.equal(all.get(hello).text,"hello theirs");
  // Yes once is enough: the next save has no question.
  await expect(() => page.click("#files-save"),true);
  await kit.until(() => all.get(hello).text === "hello mine","over the newer one");
  await status(page,"Saved");
  await expect(async () => {
    await page.fill(text,"hello next");
    await page.click("#files-save");
    await kit.until(() => all.get(hello).text === "hello next","saved again");
    await status(page,"Saved");
  });
  assert.deepEqual(dialogs,[]);
  assert.ok(!("overwrite" in saves().at(-1)) || !saves().at(-1).overwrite,"nothing is replaced unseen");

  // A file that the page has not read yet is read before it goes into a file of the computer.
  await pick(page,"door.lua");
  await expect(() => page.click("#files-tabs [aria-selected=true] .shut"),true);
  await again(page);
  await show(page);
  await command(page,"edit "+door);
  await ready(page,all.get(door).text);
  await pick(page,"greeting.txt");
  await ready(page,"hello next");
  await again(page);
  await show(page);
  await pick(page,"greeting.txt");
  await page.click('#files-tabs [role=tab]:has-text("door.lua")',{button:"right"});
  const waiting = page.waitForEvent("download");
  await page.click('[role=menuitem]:has-text("Save as a file")');
  assert.equal(fs.readFileSync(await (await waiting).path(),"utf8"),all.get(door).text);

  // Two pages with the same file.
  const other = await visit();
  await show(other);
  await pick(other,"greeting.txt");
  await ready(other,"hello next");
  await pick(page,"greeting.txt");
  await ready(page,"hello next");
  await other.fill(text,"from the other");
  await other.click("#files-save");
  await status(other,"Saved");
  await ready(page,"from the other");
  // With changes here, the save of the other page does not count as one of this page.
  await page.fill(text,"from this one");
  await other.fill(text,"the other again");
  await other.click("#files-save");
  await status(other,"Saved");
  await status(page,"saved from another window");
  assert.equal(await page.inputValue(text),"from this one");
  assert.ok((await tabs(page)).includes("greeting.txt ●"));
  await expect(() => page.click("#files-save"),false);
  assert.match(dialogs[0],/newer one/);
  assert.equal(all.get(hello).text,"the other again");
  await other.close();

  // A new tab is called new, and one that was there is not.
  await pick(page,"door.lua");
  await page.focus(text);
  now.edit("/hall/rules.txt");
  await status(page,"“rules.txt” was opened in a new tab");
  now.edit("/hall/rules.txt");
  await status(page,"“rules.txt” was opened again");

  // The game closes a file while its words wait for the page. They come back with a word about it.
  await page.goto("about:blank");
  now.send("Close",{id:[...now.open].find(([,one]) => one.name === hello)[0]});
  await page.waitForTimeout(300);
  await page.goto(kit.url);
  await page.waitForSelector("#line:enabled");
  await show(page);
  await pick(page,"greeting.txt");
  await ready(page,"from this one");
  await page.click("#files-save");
  await status(page,"has closed this text");

  // The window has to know of changes even while Files is closed, and Quit tells of them.
  await page.click("#files-close");
  assert.ok(await page.evaluate(() => Files.warning().includes("not saved")));

  // The answer to a save comes after its time, during the next one. Then it was not for the next one.
  await show(page);
  await pick(page,"door.lua");
  await ready(page,all.get(door).text);
  const id = [...now.open].find(([,one]) => one.name === door)[0];
  await page.fill(text,"late 1");
  // What the game says to a save is lost here, and this test answers itself.
  const quiet = kit.socket.write.bind(kit.socket);
  kit.socket.write = data => dead && Buffer.isBuffer(data) && data.includes("Client.Edit.") ? true : quiet(data);
  dead = true;
  await page.click("#files-save");
  await page.waitForFunction(() => /did not answer/.test(document.getElementById("files-message").textContent),undefined,{timeout:30_000});
  await page.fill(text,"late 2");
  await page.click("#files-save");
  await status(page,"Saving…").catch(() => status(page,"Sending…"));
  dead = false;
  now.send("Saved",{id,version:"1"});
  await kit.until(async () => (await tabs(page)).includes("door.lua"),"taken for saved");
  now.send("Error",{id,message:"No."});
  await status(page,"No.");
  assert.ok((await tabs(page)).includes("door.lua ●"),"the second text is not saved");

  // Words typed while a save is on its way belong to the saved text: no question at the next save.
  await page.fill(text,"late 3");
  dead = true;
  await page.click("#files-save");
  await kit.until(() => saves().at(-1).text === "late 3","sent");
  await page.fill(text,"late 4");
  dead = false;
  now.send("Saved",{id,version:"2"});
  await status(page,"Saved, and changed since");
  const count = saves().length;
  await expect(async () => {
    await page.click("#files-save");
    await kit.until(() => saves().length > count,"sent at once");
  });
  assert.deepEqual(dialogs,[]);
  assert.equal(saves().at(-1).version,"2");

  // A file full of quotes without a partner does not stop the page.
  const spent = await page.evaluate(() => {
    const code = document.createElement("div"), field = document.createElement("textarea"), times = [];
    for (const [paint,text] of [[Paper.paintC,"'"+"\\'".repeat(120_000)],[Paper.paintC,"'a ".repeat(80_000)],[Paper.paintC,"/* ".repeat(80_000)],[Paper.paintC,'"\\'.repeat(120_000)],
      [AutomationEditor.paintLua,"[[".repeat(120_000)],[AutomationEditor.paintLua,"[=".repeat(120_000)],[AutomationEditor.paintLua,"'\\'".repeat(80_000)]]) {
      const from = performance.now();
      field.value = text;
      paint(field,code);
      times.push(Math.round(performance.now()-from));
      if (paint === Paper.paintC && code.textContent !== "" && code.textContent !== text+"\n") times.push("other text");
    }
    return times;
  });
  assert.ok(spent.every(ms => ms < 1500),"painting took "+spent);
  // A comment keeps its color over its lines, and a name after a quote is no text.
  const colors = await page.evaluate(() => {
    const code = document.createElement("div"), field = document.createElement("textarea");
    field.value = "/* one\ntwo */ x = 'name;\ny = 'c'; z = '\\'';";
    Paper.paintC(field,code);
    return [...code.querySelectorAll("*")].map(one => one.className+" "+one.textContent);
  });
  assert.ok(colors.some(one => one.includes("/* one\ntwo */")) || colors.filter(one => /comment/.test(one)).length === 2,String(colors));
  assert.ok(colors.some(one => one.endsWith(" 'c'")) && colors.some(one => one.endsWith(" '\\''")) && !colors.some(one => one.includes("'name")),String(colors));
  assert.deepEqual(kit.errors,[]);
  console.log("Files safe texts: PASS");
} finally {
  await kit.end();
}
