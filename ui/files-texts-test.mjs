import assert from "node:assert/strict";
import { shot, start, windowed } from "./notepad-kit.mjs";

const { bar, status, tabs } = windowed("files");

// Texts that a script opens. The game's words start it, so the page needs no command.
const kit = await start(`
stored = {}
function edit(title, text)
  assert(mistOpenText(title, text, function(new)
    if new:find("refuse") then return false, "Line 2: missing ;" end
    if new:find("later") then waiting = title return false, "Sending…" end
    stored[title] = new
    send("stored " .. #new)
  end))
end
tempRegexTrigger("^open (\\\\S+) (.*)$", function() edit(matches[2], (matches[3]:gsub("|", "\\n"))) end)
tempRegexTrigger("^arrived$", function() mistTextSaved(waiting, true, "Stored on the game") end)
tempRegexTrigger("^broken$", function() mistOpenText("broken", "", function() error("no disk") end) end)
tempRegexTrigger("^reset$", function() resetProfile() end)
`);
try {
  let page = await kit.visit();
  const say = line => kit.socket.write(line+"\r\n"), text = "#files-text";
  const chosen = () => page.getAttribute("#files-tabs [aria-selected=true]","title");
  say("open heal.lua local a = 1|local b = 2|return a");
  await page.waitForSelector("#files-text:focus:not([readonly])");
  assert.deepEqual(await tabs(page),["heal.lua"]);
  assert.equal(await page.inputValue(text),"local a = 1\nlocal b = 2\nreturn a");
  assert.equal(await page.textContent("#files-lines"),"1\n2\n3");
  assert.ok(await page.isHidden("#notepad"),"never among the notes");
  for (const id of ["side","folders"]) assert.ok(await page.isHidden("#files-"+id),"no folders without a game that offers them");
  await status(page,"Opened by a script");
  // The numbers stand beside their lines, and the marks of Find behind their words.
  const heights = await page.evaluate(() => ["text","lines"].map(id => { const s = getComputedStyle(document.getElementById("files-"+id)); return s.lineHeight+s.paddingTop; }));
  assert.equal(heights[0],heights[1]);

  // Nothing is saved by itself. Ctrl+S hands it over, once.
  await page.keyboard.press("Control+End");
  await page.keyboard.type(" + b");
  await status(page,"Not saved");
  assert.equal(await page.locator("#files-tabs .unsaved").count(),1);
  await shot(page,"notes-package");
  for (const width of [560,461,460,288]) await bar(page,width);
  await shot(page,"notes-package-narrow");
  await bar(page,560);
  await page.waitForTimeout(1000);
  assert.equal(kit.received,"");
  await page.keyboard.press("Control+s");
  await kit.until(() => kit.received.includes("stored 36"),"the script got the text");
  await status(page,"Saved");
  assert.equal(await page.locator("#files-tabs .unsaved").count(),0);

  // A script can say no, or answer later.
  await page.fill(text,"refuse");
  await page.click("#files-save");
  await status(page,"Line 2: missing ;");
  assert.equal(await page.textContent("#files-message"),"Line 2: missing ;","a problem has a line of its own");
  await shot(page,"notes-problem");
  assert.equal(await page.locator("#files-tabs .unsaved").count(),1);
  await page.fill(text,"later");
  await page.click("#files-save");
  await status(page,"Sending…");
  assert.equal(await page.locator("#files-tabs .unsaved").count(),1);
  say("arrived");
  await status(page,"Stored on the game");
  assert.equal(await page.textContent("#files-message"),"","good news stays in the bar");
  assert.equal(await page.locator("#files-tabs .unsaved").count(),0);

  // Another text opens beside it without taking the keyboard from somebody who types here.
  await page.focus(text);
  say("open two.lua second");
  await status(page,"“two.lua” was opened");
  assert.equal(await chosen(),"heal.lua");
  assert.deepEqual(await tabs(page),["heal.lua","two.lua"]);
  // With a command begun, the text shows and the keyboard stays.
  await page.fill("#line","kill ");
  say("open three.lua third");
  await kit.until(async () => await chosen() === "three.lua","shown");
  assert.equal(await page.evaluate(() => document.activeElement.id),"line");
  await page.fill("#line","");

  // The same title again: new words, unless the player has changed theirs.
  say("open three.lua newer");
  await page.waitForFunction(() => document.getElementById("files-text").value === "newer");
  await page.fill(text,"mine");
  await page.focus("#line");
  say("open three.lua newest");
  await status(page,"Your changes are kept");
  assert.equal(await page.inputValue(text),"mine");

  // Unsaved words survive a reload of the page and still count as unsaved.
  // The browser asks first.
  const asked = [];
  page.once("dialog",dialog => { asked.push(dialog.type()); void dialog.accept(); });
  await page.goto("about:blank");
  assert.deepEqual(asked,["beforeunload"]);
  await page.goto(kit.url);
  await page.waitForSelector("#line:enabled");
  assert.ok(!await page.isVisible("#files"),"texts from before do not open the window");
  await page.click("#tools-menu summary");
  await page.click("#files-open");
  await page.click('#files-tabs [role=tab]:has-text("three.lua")');
  await page.waitForFunction(() => document.getElementById("files-text").value === "mine");
  await status(page,"Not saved");

  // Closing asks first.
  page.once("dialog",dialog => dialog.dismiss());
  await page.click("#files-tabs [aria-selected=true] .shut");
  assert.ok((await tabs(page)).some(name => name.startsWith("three.lua")));
  page.once("dialog",dialog => dialog.accept());
  await page.click("#files-tabs [aria-selected=true] .shut");
  await kit.until(async () => (await tabs(page)).join() === "heal.lua,two.lua","closed");

  // An error in the script is told, and the words stay.
  say("broken");
  await kit.until(async () => (await tabs(page)).includes("broken"),"opened");
  await page.click('#files-tabs [title="broken"]');
  await page.waitForSelector("#files-text:focus:not([readonly])");
  await page.keyboard.type("words");
  await page.keyboard.press("Control+s");
  await status(page,"no disk");
  assert.equal(await page.inputValue(text),"words");

  // The scripts start again. Their texts are gone, but not the words, not even at a reload of the page.
  // The page starts again by itself, without a question.
  say("reset");
  await page.waitForSelector("#files",{state:"hidden"});
  await page.waitForSelector("#line:enabled");
  await page.waitForFunction(() => /Files/.test(document.getElementById("notice").textContent));
  say("open other.lua first text of the new script");
  await kit.until(async () => (await tabs(page)).includes("other.lua"),"opened");
  assert.deepEqual(await tabs(page),["broken ●","other.lua"]);
  await page.click('#files-tabs [title="broken"]');
  await status(page,"The script that opened this text has ended");
  page.once("dialog",dialog => void dialog.accept());
  await page.goto("about:blank");
  await page.goto(kit.url);
  await page.waitForSelector("#line:enabled");
  await page.click("#tools-menu summary");
  await page.click("#files-open");
  await page.click('#files-tabs [title="broken"]');
  assert.equal(await page.inputValue(text),"words");
  await status(page,"The script that opened this text has ended");
  // The same text of the new script takes them up.
  await page.focus("#line");
  say("open broken x");
  await status(page,"Your changes are kept");
  const newer = [];
  page.once("dialog",dialog => { newer.push(dialog.message()); void dialog.accept(); });
  await page.click("#files-save");
  await kit.until(() => kit.received.includes("stored 5"),"saved by the new script");
  assert.match(newer.join(),/newer one/);
  await kit.until(async () => (await tabs(page)).join() === "other.lua,broken","shown as saved");
  assert.deepEqual(kit.errors,[]);
  console.log("Files texts: PASS");
} finally {
  await kit.end();
}
