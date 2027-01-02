import assert from "node:assert/strict";
import { shot, start, windowed } from "./notepad-kit.mjs";
import { files, play } from "../tools/edit-game.mjs";

// The folders of the game, file names as links, new files and what the game can do with a file.
const { bar, status, tabs } = windowed("files");
const all = files(), log = [];
let now;
const kit = await start("",{width:1100,height:760},socket => { now = play(socket,all,(name,body) => log.push([name,body])); });
try {
  const page = await kit.visit();
  const text = "#files-text", asked = () => log.filter(([name]) => name === "Client.Edit.Get").map(([,body]) => body);
  const names = () => page.locator("#files-list > *").evaluateAll(all => all.map(row => row.dataset.name));
  const row = name => page.locator(`#files-list > [data-name="${name}"]`);
  const shows = value => page.waitForFunction(value => document.getElementById("files-text").value === value,value);
  const inside = path => page.waitForFunction(path => document.getElementById("files-where").value === path,path);
  const trouble = words => page.waitForFunction(words => document.getElementById("files-trouble").textContent.includes(words),words);
  const caret = () => page.evaluate(() => [document.activeElement.id,document.getElementById("files-place").textContent]);
  const answer = (yes,pattern) => new Promise(done => page.once("dialog",async dialog => {
    assert.match(dialog.message(),pattern);
    await (yes ? dialog.accept() : dialog.dismiss());
    done();
  }));
  const go = async path => { await page.fill("#files-where",path); await page.press("#files-where","Enter"); };

  // The entry shows when the game offers files. It opens on the folder that the game names.
  await page.waitForSelector('#toolbar [data-for="files-open"]');
  await page.click('#toolbar [data-for="files-open"]');
  await inside("/hall");
  assert.deepEqual(await names(),["rooms/","book.txt","door.lua","greeting.txt","rules.txt"],"folders first, and no hidden one");
  assert.ok(await page.isVisible("#files-empty"));
  assert.ok(await page.isHidden("#files-save"));

  // By mouse: into a folder, to a file, back and up.
  await row("rooms/").click();
  await inside("/hall/rooms");
  assert.deepEqual(await names(),["attic.c","cellar.c"]);
  await row("attic.c").click();
  await page.waitForSelector(text+":focus:not([readonly])");
  assert.match(await page.inputValue(text),/The attic/);
  assert.deepEqual(await tabs(page),["attic.c"]);
  assert.equal(await row("attic.c").getAttribute("aria-selected"),"true");
  assert.equal(await page.textContent("#files-path"),"/hall/rooms/attic.c");
  assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll("#files-code [class]")].slice(0,4).map(s => s.className+" "+s.textContent)),
    ["lua-keyword inherit",'lua-string "/std/room"',"lua-keyword void","lua-call create"]);
  await shot(page,"files-folders");
  await page.click("#files-up");
  await inside("/hall");
  await page.click("#files-back");
  await inside("/hall/rooms");
  await page.click("#files-back");
  await inside("/hall");
  assert.ok(await page.isDisabled("#files-back"));

  // By keyboard.
  await row("rooms/").focus();
  await page.keyboard.press("Enter");
  await inside("/hall/rooms");
  await page.waitForFunction(() => document.activeElement.dataset.name === "attic.c");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await shows(all.get("/hall/rooms/cellar.c").text);
  await page.waitForSelector(text+":focus");
  await row("cellar.c").focus();
  await page.keyboard.press("Backspace");
  await inside("/hall");

  // The field takes a file with a line, or a way from here. The game finds out what it means.
  await go("rooms/../rooms/attic.c:4");
  await kit.until(async () => (await caret()).join() === "files-text,Line 4, column 1","at the line");
  assert.deepEqual(await tabs(page),["attic.c","cellar.c"],"no second tab for one file");
  await go("~");
  await inside("/hall");
  await page.click("#files-place");
  await page.keyboard.type("2");
  await page.keyboard.press("Enter");
  assert.deepEqual(await caret(),[ "files-text","Line 2, column 1" ]);
  await page.keyboard.press("Control+g");
  await page.keyboard.press("Escape");
  assert.ok(await page.isVisible("#files") && await page.isVisible("#files-place"),"Escape closes the field alone");

  // A refused name says why, and the list stays.
  await go("/hall/secret/plan.txt");
  await trouble("/hall/secret/plan.txt does not exist");
  assert.equal((await names()).length,5);

  // A file that is not there can be made. It is made by saving it.
  let question = answer(false,/cook\.c does not exist.*Make a new file/);
  await go("rooms/cook.c");
  await question;
  await trouble("does not exist");
  assert.ok(!asked().some(one => one.create));
  question = answer(true,/Make a new file/);
  await go("rooms/cook.c");
  await question;
  await status(page,"New file, not saved yet");
  assert.ok(!all.has("/hall/rooms/cook.c"));
  await page.waitForSelector(text+":focus:not([readonly])");
  await page.keyboard.type("void create() {\nset_short(\"Cook\");\n}");
  assert.equal(await page.inputValue(text),"void create() {\n    set_short(\"Cook\");\n}","indented like code");
  question = answer(true,/not encrypted/);
  await page.keyboard.press("Control+s");
  await question;
  await status(page,"Saved");
  assert.match(all.get("/hall/rooms/cook.c").text,/Cook/);
  await row("rooms/").click();
  await inside("/hall/rooms");
  await page.click("#files-refresh");
  await kit.until(async () => (await names()).includes("cook.c"),"listed");

  // What the game can do with a file, as it is there.
  now.say("The door is written in /hall/door.lua:2, see also (attic.c)");
  now.say("No files: http://example.com/a.c http://b:80/x.c http://b/x?y=z.c me@attic.txt");
  const link = page.locator("#log > div",{hasText:"The door is written"}).locator(".file-link");
  await link.first().waitFor();
  assert.deepEqual(await link.allInnerTexts(),["/hall/door.lua:2","attic.c"]);
  const others = page.locator("#log > div",{hasText:"No files:"});
  await others.waitFor();
  assert.equal(await others.locator(".file-link").count(),0);
  await page.click("#files-close");
  await link.first().click();
  await page.waitForSelector("#files-actions button");
  await kit.until(async () => (await caret()).join() === "files-text,Line 2, column 1","the line of the link");
  await page.keyboard.type("x");
  await page.click("#files-actions button");
  await status(page,"Save first");
  await page.keyboard.press("Control+z");
  await page.focus(text);
  await page.keyboard.press("Control+z");
  await kit.until(async () => await page.inputValue(text) === all.get("/hall/door.lua").text,"undone");
  question = answer(true,/for everybody/);
  await page.click("#files-actions button");
  await question;
  await status(page,"Loaded");
  // A problem is marked in the text while the player mends it, until the next answer.
  now.send("Done",{id:[...now.open].find(([,one]) => one.name === "/hall/door.lua")[0],message:"Line 3: no",line:3});
  await status(page,"Line 3: no");
  assert.ok(await page.isVisible("#files-spot"));
  const spot = await page.locator("#files-spot").boundingBox(), third = await page.evaluate(() => {
    const range = new Range(), lines = document.getElementById("files-lines"), at = lines.textContent.indexOf("3");
    range.setStart(lines.firstChild,at);
    range.setEnd(lines.firstChild,at+1);
    return range.getBoundingClientRect().toJSON();
  });
  assert.ok(Math.abs(spot.y+spot.height/2-third.y-third.height/2) < 3,"behind its line");
  await shot(page,"files-problem");
  await page.focus(text);
  await page.keyboard.type("y");
  assert.ok(await page.isVisible("#files-spot"));
  now.send("Done",{id:[...now.open].find(([,one]) => one.name === "/hall/door.lua")[0],message:"Fine"});
  await status(page,"Fine");
  assert.ok(await page.isHidden("#files-spot"));

  // Exact links, for names that say nothing by themselves.
  await page.fill("#line","links");
  await page.press("#line","Enter");
  await page.locator(".file-link",{hasText:/^greeting$/}).click();
  await shows(all.get("/hall/greeting.txt").text);
  // A link to a file that is missing does not offer to make it.
  now.say("no /hall/none.txt here");
  await page.locator(".file-link",{hasText:"none.txt"}).click();
  let questions = 0;
  page.on("dialog",dialog => { questions++; void dialog.dismiss(); });
  await trouble("none.txt does not exist");
  assert.equal(questions,0);

  // The player goes on to the game while a file is still opening. The keyboard stays there.
  let release;
  const held = new Promise(done => release = done);
  await page.route("**/notepad",async route => { await held; await route.continue(); });
  await page.locator(".file-link",{hasText:/^attic$/}).evaluate(link => link.click());
  await page.waitForFunction(() => document.querySelector("#files-tabs [aria-selected=true]").title.endsWith("attic.c"));
  await page.focus("#line");
  const reply = page.waitForResponse("**/notepad");
  release();
  await reply;
  await page.waitForTimeout(200);
  assert.equal(await page.evaluate(() => document.activeElement.id),"line");
  await page.unroute("**/notepad");

  // A tab closes with its ×, the middle button, Delete and Ctrl+W.
  const count = async n => kit.until(async () => (await tabs(page)).length === n,n+" tabs");
  await count(5);
  await page.click('#files-tabs [title="/hall/greeting.txt"] .shut');
  await count(4);
  await page.click('#files-tabs [title="/hall/rooms/attic.c"]',{button:"middle"});
  await count(3);
  await page.click('#files-tabs [title="/hall/rooms/cellar.c"]');
  // A click gives the text the keyboard, once it is read.
  await page.waitForFunction(() => document.activeElement.id === "files-text");
  await page.focus("#files-tabs [aria-selected=true]");
  await page.keyboard.press("Delete");
  await count(2);

  // Little room: the folders and the file take turns.
  for (const width of [880,601,600,460,320]) await bar(page,width);
  await page.waitForFunction(() => !document.getElementById("files-side").checkVisibility());
  await shot(page,"files-narrow");
  await page.click("#files-folders");
  assert.ok(await page.isVisible("#files-side") && await page.isHidden("#files-area"));
  await shot(page,"files-narrow-folders");
  // The answer about the folder comes while the file is still on its way.
  await page.evaluate(() => {
    document.getElementById("files-refresh").click();
    const row = document.querySelector('#files-list [data-name="cellar.c"]');
    row.focus();
    row.click();
  });
  await page.waitForSelector(text+":focus");

  // Nothing of it is there when the game no longer offers it.
  now.send("Offer",{});
  await page.waitForFunction(() => !document.querySelector(".file-link") && !document.getElementById("files-side").checkVisibility());
  assert.ok(await page.isHidden("#files-folders"));
  kit.socket.destroy();
  await page.waitForSelector("#line:disabled").catch(() => {});
  assert.deepEqual(kit.errors,[]);
  console.log("Files and folders: PASS");
} finally {
  await kit.end();
}
