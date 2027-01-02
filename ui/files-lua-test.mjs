import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { shot, start, windowed } from "./notepad-kit.mjs";

const { status } = windowed("files");

// A text named like heal.lua gets the colors, the indenting and the names of the Lua editor.
const kit = await start(`
local function names()
  local all = {}
  for name, value in pairs(_G) do
    if type(name) == "string" and type(value) == "function" then all[#all+1] = name end
  end
  return table.concat(all, " ")
end
local before = names()
tempRegexTrigger("^open (\\\\S+) (.*)$", function()
  mistOpenText(matches[2], (matches[3]:gsub("|", "\\n")), function(new) send("stored " .. new:gsub("\\n", "|")) end)
end)
tempRegexTrigger("^names$", function() send("names " .. before .. " done") end)
`);
try {
  const page = await kit.visit();
  const say = line => kit.socket.write(line+"\r\n"), text = "#files-text", hints = page.locator(".lua-names:popover-open");
  const value = () => page.inputValue(text), press = key => page.keyboard.press(key), type = words => page.keyboard.type(words);
  const caret = () => page.evaluate(() => { const t = document.getElementById("files-text"); return [t.selectionStart,t.selectionEnd]; });
  say("open heal.lua local hp = 10 -- low|if hp < 20 then|  send(\"drink\")|end");
  await page.waitForSelector(text+":focus:not([readonly])");

  // The colors lie exactly behind the letters, and scroll with them.
  assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll("#files-code [class]")].map(s => s.className.slice(4)+" "+s.textContent)),
    ["keyword local","number 10","comment -- low","keyword if","number 20","keyword then","call send","string \"drink\"","keyword end"]);
  const look = await page.evaluate(() => ["text","code","lines"].map(id => { const s = getComputedStyle(document.getElementById("files-"+id)); return [s.fontSize,s.lineHeight,s.paddingTop,s.tabSize].join(); }));
  assert.equal(look[0],look[1]);
  assert.equal(look[0],look[2]);
  assert.equal(await page.evaluate(() => getComputedStyle(document.getElementById("files-text")).color),"rgba(0, 0, 0, 0)");
  await shot(page,"notes-lua");

  // A new line keeps its place, and is deeper inside a block.
  const write = async (words,expected) => {
    await press("Control+a");
    await press("Delete");
    await type(words);
    assert.equal(await value(),expected,words);
  };
  const names = async () => (await hints.innerText()).split("\n").filter(Boolean);
  await write("if hp then\nsend('a')\nend\nsen","if hp then\n  send('a')\nend\nsen");
  await write("if a then\nx()\nelseif b then\ny()\nelse\nz()\nend\nsen","if a then\n  x()\nelseif b then\n  y()\nelse\n  z()\nend\nsen");
  await write("tempTimer(1, function()\nfor i = 1, 2 do\nsend(i)\nend\nend)\nsen","tempTimer(1, function()\n  for i = 1, 2 do\n    send(i)\n  end\nend)\nsen");
  await write("local t = {\na = 1,\n}\nrepeat\nx()\nuntil y\nsen","local t = {\n  a = 1,\n}\nrepeat\n  x()\nuntil y\nsen");
  await write("if a and\n  b then\nx()\nend\nsen","if a and\n  b then\n  x()\nend\nsen");
  await write("if a then return end\nx()\nsen","if a then return end\nx()\nsen");
  // Names that only begin like `end` and `else` stay where they are.
  await write("do\nendurance = 1\nelsewhere = 2\nsen","do\n  endurance = 1\n  elsewhere = 2\n  sen");
  // Words in strings and comments open nothing. A long string gets no spaces.
  await write("x = 'then' -- do\nsen","x = 'then' -- do\nsen");
  await write("do\nx = [[\na\nb]]\nsen","do\n  x = [[\na\nb]]\nsen");
  await write("\tdo\nx()\nsen","\tdo\n\t\tx()\n\t\tsen");

  // The browser can undo what the editor wrote.
  await write("do\nsen","do\n  sen");
  for (let i=0; i<12 && await value(); i++) await press("Control+z");
  await kit.until(async () => !(await value()).includes("sen"),"undone");

  // The shortcuts for lines.
  await press("Control+a");
  await press("Delete");
  await type("one()\ntwo()");
  await press("Alt+ArrowUp");
  assert.equal(await value(),"two()\none()");
  await press("Control+/");
  assert.equal(await value(),"-- two()\none()");
  await press("Control+z");
  assert.equal(await value(),"two()\none()","one step back");
  await press("Control+Shift+K");
  assert.equal(await value(),"one()");
  await press("Control+]");
  assert.equal(await value(),"  one()");
  await press("End");
  await press("Control+Shift+Backslash");
  await status(page,"Matching bracket on line 1");
  assert.deepEqual(await caret(),[5,6]);

  // Without the preference, names come only with Ctrl+Space.
  await press("Control+a");
  await press("Delete");
  await type("setRoomUser");
  assert.ok(await hints.isHidden());
  await page.evaluate(() => { document.body.dataset.luaAuto = "4"; });

  // Names beside the cursor: Tab takes the first one, and Enter one that was chosen.
  await press("Control+a");
  await press("Delete");
  await type("local myTarget = 1\nmyT");
  assert.ok(await hints.isHidden(),"too short");
  await press("Control+Space");
  assert.deepEqual((await names())[0],"myTarget");
  await press("Tab");
  assert.equal(await value(),"local myTarget = 1\nmyTarget");
  assert.ok(await page.evaluate(() => document.activeElement.id === "files-text"),"Tab stayed");
  assert.ok(await hints.isHidden(),"nothing more to suggest");
  await press("Enter");
  await type("setRoomUser");
  assert.match(await hints.innerText(),/setRoomUserData[^]*1\/1/);
  const at = await hints.boundingBox(), row = await page.evaluate(() => document.getElementById("files-code").lastElementChild.getBoundingClientRect().toJSON());
  assert.ok(at.y >= row.bottom-1 && at.y < row.bottom+10 || at.y+at.height <= row.top+1 && at.y+at.height > row.top-10,"beside the line");
  await press("Escape");
  assert.ok(await hints.isHidden() && await page.isVisible(text),"Escape closes the names, not the notepad");
  await press("Control+Space");
  await press("Escape");
  await press("Backspace");
  await type("r");
  assert.ok(await hints.isVisible());
  await press("Enter");
  assert.equal(await value(),"local myTarget = 1\nmyTarget\nsetRoomUser\n","Enter alone is a new line");
  await type("getRoom");
  await shot(page,"notes-lua-names");
  assert.match(await hints.locator("[role=status]").textContent(),/^getRoomArea 1\/\d+/,"read aloud");
  await press("ArrowDown");
  await press("ArrowDown");
  const second = (await names())[1];
  await press("Enter");
  assert.ok((await value()).endsWith("\n"+second));
  await press("Enter");
  await type("tempReg");
  await hints.locator("div > div",{hasText:"tempRegexTrigger"}).click();
  assert.ok((await value()).endsWith("\ntempRegexTrigger"));
  await type("('tempReg");
  assert.ok(await hints.isHidden(),"nothing in a string");

  // A long line: the cursor stays in sight, with the colors under it.
  await press("End");
  await type("') "+"x".repeat(200));
  await page.waitForFunction(() => {
    const t = document.getElementById("files-text"), c = new DOMMatrix(getComputedStyle(document.getElementById("files-code")).transform);
    return t.scrollLeft > 100 && Math.abs(c.e+t.scrollLeft) < 1;
  });

  // Ctrl+S works, and other texts stay plain.
  await press("Control+s");
  await kit.until(() => kit.received.includes("stored local myTarget = 1|myTarget|"),"saved");
  say("open plain.txt if a then");
  await page.waitForSelector('#files-tabs [aria-selected=true]:has-text("plain.txt")').catch(async () =>
    page.click('#files-tabs [role=tab]:has-text("plain.txt")'));
  // The tab opens before its words are there.
  await page.waitForFunction(() => document.getElementById("files-text").value === "if a then");
  await page.focus(text);
  await press("Control+End");
  await press("Enter");
  await type("setRoomUser");
  assert.equal(await value(),"if a then\nsetRoomUser");
  assert.ok(await hints.isHidden());
  await press("Control+Space");
  assert.ok(await hints.isHidden());
  await press("Control+/");
  assert.equal(await value(),"if a then\nsetRoomUser");
  assert.equal(await page.locator("#files-code > *").count(),0);

  // Every name in the list exists in a new session, and every function of a session is in it.
  say("names");
  await kit.until(() => / done\b/.test(kit.received),"names");
  const real = new Set(/names (.*) done/.exec(kit.received)[1].split(" "));
  const source = fs.readFileSync(process.env.AUTOMATION_JS ?? path.join(import.meta.dirname,"../desktop/launcher/automation.js"),"utf8");
  const listed = ["luaBase","luaApi"].flatMap(name =>
    [...new RegExp(`const ${name} = \\(([^)]*)\\)`).exec(source)[1].matchAll(/"([^"]*)"/g)].map(m => m[1]).join("").split(" "));
  const own = "GeyserReposition _comp __gmcp_merge_gmcp_sub_tables __printTable handleWindowResizeEvent rearmLazyGlobals pumpEvents showUnzipProgress showHandlerError dispatchEventToFunctions onConnect".split(" ");
  assert.ok(listed.length > 800);
  assert.deepEqual(listed.filter(name => !real.has(name)),[],"not in a session");
  assert.deepEqual([...real].filter(name => !listed.includes(name) && !own.includes(name)),[],"missing from luaApi in automation.js, or internal");
  assert.deepEqual(kit.errors,[]);
  console.log("Files Lua: PASS");
} finally {
  await kit.end();
}
