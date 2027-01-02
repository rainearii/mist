import assert from "node:assert/strict";
import { shot, start, windowed } from "./notepad-kit.mjs";

const { status, tabs } = windowed("files");
import { files, play } from "../tools/edit-game.mjs";

// Texts that the game itself opens with GMCP Client.Edit, played against the example game.
const all = files(), log = [];
// The example game cuts at 30000: here an emoji would stand across the cut.
const first = all.get("/hall/book.txt");
first.text = first.text.slice(0,29_999)+"🐉"+first.text.slice(29_999);
let now;
const kit = await start("",undefined,socket => { now = play(socket,all,(name,body) => log.push([name,body])); });
try {
  const page = await kit.visit();
  const text = "#files-text", file = name => all.get(name);
  const command = async line => { await page.fill("#line",line); await page.press("#line","Enter"); };
  // Somebody else changes the file. Done when the game has done it, not when the page has sent it.
  const change = async name => {
    const before = file(name).text;
    await command("change "+name);
    await kit.until(() => file(name).text !== before,"changed");
  };
  // The browser itself needs many seconds to type thousands of lines.
  const put = value => page.evaluate(value => {
    const text = document.getElementById("files-text");
    text.focus();
    text.value = value;
    text.dispatchEvent(new Event("input"));
  },value);
  const saves = () => log.filter(([name]) => name === "Client.Edit.Save").map(([,body]) => body);
  const ready = value => page.waitForFunction(value => {
    const text = document.getElementById("files-text");
    return text.value === value && !text.closest("[hidden]");
  },value);
  // Every question is answered here. One that the test does not expect is refused, and fails it.
  let reply;
  const surprises = [];
  page.on("dialog",async dialog => {
    const [answer,done] = reply ?? [false,words => surprises.push(words)], words = dialog.message();
    reply = undefined;
    await (answer ? dialog.accept() : dialog.dismiss());
    done(words);
  });
  const asked = answer => new Promise((done,fail) => {
    const missing = Error("no question");
    reply = [answer,done];
    setTimeout(() => fail(missing),7000).unref();
  });
  await kit.until(() => log.some(([name,body]) => name === "Core.Supports.Set" && body.includes("Client.Edit 1")),"announced");

  await command("edit /hall/greeting.txt");
  await ready("Welcome to the hall.\nMind the step.");
  assert.deepEqual(await tabs(page),["greeting.txt"]);
  // The command that opened it can still stand in the command line, selected. Nobody is writing one.
  assert.equal(await page.evaluate(() => document.activeElement.id),"files-text");
  assert.equal(await page.getAttribute("#files-tabs [aria-selected=true]","title"),"/hall/greeting.txt");
  await status(page,"Saved");

  // Without encryption the first save asks, and "no" sends nothing.
  const typed = "Welcome, “friend”.\n\tMind the \\ step.";
  await page.fill(text,typed);
  let answer = asked(false);
  await page.click("#files-save");
  assert.match(await answer,/not encrypted/);
  await status(page,"Not saved");
  assert.equal(saves().length,0);
  answer = asked(true);
  await page.click("#files-save");
  assert.match(await answer,/not encrypted/);
  await status(page,"Saved");
  assert.equal(file("/hall/greeting.txt").text,typed);
  assert.equal(await page.locator("#files-tabs .unsaved").count(),0);

  // It does not ask again, and the next save uses the new version.
  await page.fill(text,"Hello!");
  await page.keyboard.press("Control+s");
  await kit.until(() => file("/hall/greeting.txt").text === "Hello!","saved again");
  await status(page,"Saved");

  // A problem has its line, and a button that leads there.
  await command("edit /hall/door.lua");
  await ready("local open = false\nfunction knock()\n  open = true\nend\n");
  await page.waitForSelector("#files-paper.painted");
  await page.fill(text,"local open = false\nfunction knock()\n  eror()\nend\n");
  await page.click("#files-save");
  await status(page,'Line 3: unknown word "eror"');
  await shot(page,"game-problem");
  await page.click("#files-message button");
  assert.deepEqual(await page.evaluate(() => { const t = document.getElementById("files-text"); return [document.activeElement === t,t.selectionStart]; }),[true,38]);
  assert.match(file("/hall/door.lua").text,/open = true/,"refused");
  await page.fill(text,"local open = true\n");
  await page.click("#files-save");
  await status(page,"Saved");

  // Somebody else's change is not overwritten without a question.
  await change("/hall/door.lua");
  await page.fill(text,"mine");
  await page.click("#files-save");
  await status(page,"has changed on the game");
  assert.match(file("/hall/door.lua").text,/Another player/);
  await shot(page,"game-conflict");
  answer = asked(false);
  await page.click("#files-save");
  assert.match(await answer,/newer one/);
  assert.match(file("/hall/door.lua").text,/Another player/);
  answer = asked(true);
  await page.click("#files-save");
  await answer;
  await kit.until(() => file("/hall/door.lua").text === "mine","overwritten on purpose");
  await status(page,"Saved");

  // Opened again while the player stands in it, without changes: the new text shows.
  await change("/hall/door.lua");
  await page.focus(text);
  now.edit("/hall/door.lua");
  await ready("mine\nAnother player was here.");
  // With changes, they stay, and the next save asks.
  await page.fill(text,"again mine");
  await change("/hall/door.lua");
  now.edit("/hall/door.lua");
  await status(page,"Your changes are kept");
  assert.equal(await page.inputValue(text),"again mine");
  answer = asked(false);
  await page.click("#files-save");
  assert.match(await answer,/newer one/);
  answer = asked(true);
  await page.click("#files-tabs [aria-selected=true] .shut");
  await answer;
  await kit.until(() => log.some(([name]) => name === "Client.Edit.Close"),"the game knows that it is closed");

  // Read only: no typing, no Save, not with the shortcut either.
  await command("edit /hall/rules.txt");
  await ready("Be kind.");
  await status(page,"Read only");
  assert.ok(await page.isHidden("#files-save"));
  assert.equal(await page.getAttribute(text,"readonly"),"");
  const before = saves().length;
  await page.focus(text);
  await page.keyboard.press("Control+s");
  await page.waitForTimeout(300);
  assert.equal(await page.textContent("#files-status"),"Read only","nothing was even tried");

  // A long text comes and goes in parts, none longer than the game wants.
  await command("edit /hall/book.txt");
  const book = file("/hall/book.txt").text;
  await ready(book);
  await put(book+"\nThe end 🐉");
  await page.keyboard.press("Control+s");
  await kit.until(() => file("/hall/book.txt").text === book+"\nThe end 🐉","the long text arrived");
  await status(page,"Saved");
  const parts = saves().slice(before);
  assert.ok(parts.length > 10 && parts.every((one,i) => one.part === i+1 && one.parts === parts.length));
  assert.ok(parts.every(one => Buffer.byteLength("Client.Edit.Save "+JSON.stringify(one))+5 <= 8000));
  assert.ok(Buffer.byteLength("Client.Edit.Save "+JSON.stringify(parts[1])) > 7500,"the room is used");
  await put("x".repeat(200_001));
  await page.keyboard.press("Control+s");
  await status(page,"the game takes 200000");
  await put("short");
  await page.keyboard.press("Control+s");
  await status(page,"Saved");

  // "Saved" and "Close" at once: done. Closed with changes: they stay to copy.
  await command("edit /hall/greeting.txt");
  await ready("Hello!");
  const id = name => [...now.open].find(([,one]) => one.name === name)[0];
  now.send("Close",{id:id("/hall/book.txt")});
  await kit.until(async () => !(await tabs(page)).includes("book.txt"),"a clean text closes");
  await page.fill(text,"unsaved words");
  now.send("Close",{id:id("/hall/greeting.txt")});
  await status(page,"The game closed this text");
  assert.equal(await page.inputValue(text),"unsaved words");
  await page.keyboard.press("Control+s");
  await status(page,"The game has closed this text");
  now.open.clear();

  // The file has changed since, so it opens beside the words that were kept.
  await change("/hall/greeting.txt");
  await command("edit /hall/greeting.txt");
  await kit.until(async () => (await tabs(page)).filter(name => name.startsWith("greeting")).length === 2,"a tab of its own");
  await ready("Hello!\nAnother player was here.");

  // The connection ends with changes in the tab. The same file on the next one takes them up again.
  await page.fill(text,"over the gap");
  kit.socket.destroy();
  await status(page,"The connection ended. Your changes are kept");
  await shot(page,"game-gone");
  await page.click("#files-save");
  await status(page,"has ended");
  // A tab closed in the meantime does not come back.
  await page.click('#files-tabs [title="/hall/rules.txt"]');
  await page.click("#files-tabs [aria-selected=true] .shut");
  await page.click("#files-tabs [role=tab] >> nth=1");
  const old = now;
  await page.evaluate(() => document.getElementById("reconnect")?.click());
  await kit.until(() => now !== old,"connected again");
  await page.waitForSelector("#line:enabled");
  await kit.until(async () => { now.edit("/hall/greeting.txt"); return now.open.size; },"opened");
  await status(page,"Opened again. Your changes are kept");
  assert.equal(await page.inputValue(text),"over the gap");
  assert.deepEqual((await tabs(page)).map(name => name.replace(" ●","")),["greeting.txt","greeting.txt"]);
  await page.click("#files-save");
  await kit.until(() => file("/hall/greeting.txt").text === "over the gap","saved on the new connection, with no question");
  assert.deepEqual(surprises,[]);
  assert.deepEqual(kit.errors,[]);
  console.log("Files game texts: PASS");
} finally {
  await kit.end();
}
