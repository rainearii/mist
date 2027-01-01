// Run with CHROMIUM pointing at a local browser. No server or rebuilt client needed.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { chromium } from "playwright-core";
import ts from "typescript";

const source = readFileSync(new URL("reader.ts", import.meta.url), "utf8");
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
try {
  const page = await browser.newPage({viewport:{width:800,height:640}});
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on("pageerror", error => errors.push(error));
  await page.setContent('<button id="review-output">Review output</button><input id="line">');
  await page.addStyleTag({content:readFileSync(new URL("dist/style.css", import.meta.url), "utf8")});
  await page.evaluate(() => { window.Speak = {on:() => !!window.reading,review:() => { window.reviews = (window.reviews ?? 0)+1; }}; });
  await page.addScriptTag({content:ts.transpileModule(source, {
    compilerOptions:{target:ts.ScriptTarget.ES2022, module:ts.ModuleKind.None}
  }).outputText});
  const toggle = page.locator("#review-output");
  const find = page.locator("#console-review button").filter({hasText:"Find"});
  const go = page.getByRole("button", {name:"Go to line",exact:true});
  const number = page.getByLabel("Go to line number");
  const query = page.getByLabel("Find in loaded output");
  const status = page.getByRole("status", {includeHidden:true});
  const list = page.getByLabel("Jump to bookmark");
  const press = key => page.keyboard.press(key);
  const update = (rows, scrollEnd, extra = {}) => page.evaluate(state => {
    window.ConsoleReview.update(state);
  }, {
    connected:true, secret:false, profileGeneration:1, profile:"test",
    host:"localhost", port:4000, transport:"telnet", scrollEnd, scrollTotal:scrollEnd,
    lines:rows.map(row => row.map(text => ({text}))), ...extra
  });
  async function open() {
    await toggle.focus();
    await press("Enter");
    assert.ok(await status.isVisible());
    assert.equal(await toggle.getAttribute("aria-expanded"), "true");
  }
  async function closed() {
    assert.ok(await query.isHidden());
    assert.equal(await query.inputValue(), "");
    assert.equal(await find.getAttribute("aria-expanded"), "false");
    assert.ok(await status.isHidden());
    assert.equal(await status.textContent(), "");
    assert.equal(await list.textContent(),"");
    assert.equal(await toggle.getAttribute("aria-expanded"), "false");
  }

  await update([], 0);
  assert.ok(await toggle.isDisabled());
  await update([[], ["red ", "door"], ["<b>room</b>"]], 103);
  await closed();
  await open();
  assert.equal(await status.getAttribute("aria-live"), "polite");
  assert.equal(await status.textContent(), "Line 103. <b>room</b>");
  assert.equal(await status.locator("b").count(), 0);
  await press("ArrowUp");
  assert.equal(await status.textContent(), "Line 102. red door");
  await press("ArrowUp");
  await press("ArrowUp");
  assert.equal(await status.textContent(), "Line 101. Blank line");
  await press("ArrowDown");
  await status.evaluate(node => {
    window.changes = 0;
    new MutationObserver(() => window.changes++).observe(node, {childList:true});
  });
  await update([["red door"], ["room"], ["new"]], 104);
  assert.equal(await status.textContent(), "Line 102. red door");
  assert.equal(await page.evaluate(() => window.changes), 0);
  await update([["room"], ["new"], ["last"]], 105);
  assert.equal(await status.textContent(), "Line 103. room");
  await press("End");
  await press("ArrowDown");
  assert.equal(await status.textContent(), "Line 105. last");
  await press("Enter");
  assert.equal(await status.textContent(), "Line 104. new");
  await press("Tab");
  await press("Tab");
  await press("Space");
  assert.equal(await status.textContent(), "Line 105. last");
  await press("Escape");
  await closed();
  assert.ok(await page.locator("#line").evaluate(input => input === document.activeElement));
  await press("ArrowUp");
  await closed();

  // Paragraph navigation ignores whitespace and timestamp-only lines.
  // Numbering is absolute even when the loaded snapshot starts after row 1.
  const paragraphs = [[], ["first"], ["continued"], ["  "], [], ["second"], ["more"],
    ["continued"], ["more"], ["middle"], ["later"], ["last"], ["tail"]];
  await update(paragraphs, 113, {lines:paragraphs.map((row, i) => i === 10
    ? [{text:"12:30 ",timestamp:true}, {text:"  "}]
    : row.map(text => ({text})))});
  await open();
  await press("Control+ArrowUp");
  assert.equal(await status.textContent(),"Line 112. last");
  await press("Control+ArrowUp");
  assert.equal(await status.textContent(),"Line 106. second");
  await page.getByRole("button",{name:"Previous paragraph"}).click();
  assert.equal(await status.textContent(),"Line 102. first");
  await press("Control+ArrowUp");
  assert.match(await status.textContent(),/^No earlier paragraph.*Line 102/);
  await page.getByRole("button",{name:"Next paragraph"}).click();
  assert.equal(await status.textContent(),"Line 106. second");
  await press("Control+ArrowDown");
  assert.equal(await status.textContent(),"Line 112. last");
  await press("Control+ArrowDown");
  assert.match(await status.textContent(),/^No later paragraph.*Line 112/);
  await press("PageUp");
  assert.equal(await status.textContent(),"Line 102. first");
  await press("PageUp");
  assert.equal(await status.textContent(),"Line 101. Blank line");
  await press("PageDown");
  assert.equal(await status.textContent(),"Line 111. 12:30   ");
  await press("PageDown");
  assert.equal(await status.textContent(),"Line 113. tail");
  await press("Control+f");
  await query.fill("draft");
  await press("PageUp");
  await press("Control+ArrowUp");
  assert.equal(await status.textContent(),"Line 113. tail");
  assert.equal(await query.inputValue(),"draft");
  await press("Escape");
  await press("Escape");
  await closed();

  const rows = [["red ", "door"], ["doorway"], ["[Door]"], ["last"]];
  await update(rows, 104);
  await open();
  await page.evaluate(() => {
    window.escapedKeys = [];
    document.addEventListener("keydown", event => {
      if (event.key !== "Control") window.escapedKeys.push(event.key);
    });
  });
  await press("Home");
  assert.equal(await status.textContent(), "Line 101. red door");
  await press("Control+g");
  assert.ok(await number.evaluate(el=>el===document.activeElement));
  for (const value of ["100", "105", "102.5", "1e2", ""]) {
    await number.fill(value);
    await press("Enter");
    assert.match(await status.textContent(), /101 to 104.*Line 101/);
  }
  await number.fill("103");
  await press("Enter");
  assert.equal(await status.textContent(),"Line 103. [Door]");
  assert.ok(await go.evaluate(el=>el===document.activeElement));
  await press("End");
  await go.click();
  await press("Escape");
  assert.ok(await number.isHidden());
  await press("Control+f");
  assert.ok(await query.evaluate(node => node === document.activeElement));
  assert.equal(await find.getAttribute("aria-expanded"), "true");
  await page.keyboard.type("DOOR");
  await press("Enter");
  assert.equal(await status.textContent(), "Wrapped. Match 1 of 3. Line 101. red door");
  await press("Enter");
  assert.equal(await status.textContent(), "Match 2 of 3. Line 102. doorway");
  await press("Shift+Enter");
  assert.match(await status.textContent(), /Line 101\. red door/);
  await press("Shift+Enter");
  assert.equal(await status.textContent(), "Wrapped. Match 3 of 3. Line 103. [Door]");
  await page.evaluate(() => window.changes = 0);
  await update([...rows, ["new door"]], 105);
  assert.equal(await page.evaluate(() => window.changes), 0);
  await press("Enter");
  assert.equal(await status.textContent(), "Match 4 of 4. Line 105. new door");
  await query.fill("[door]");
  await press("Enter");
  assert.match(await status.textContent(), /Match 1 of 1\. Line 103/);
  await query.fill("missing");
  await press("Enter");
  assert.equal(await status.textContent(), "No matches in loaded output. Line 103. [Door]");
  await press("Escape");
  assert.ok(await query.isHidden());
  assert.equal(await query.inputValue(), "");
  assert.equal(await status.textContent(), "Line 103. [Door]");
  assert.ok(await find.evaluate(node => node === document.activeElement));
  await press("Escape");
  await closed();
  assert.deepEqual(await page.evaluate(() => window.escapedKeys), []);
  assert.equal(await page.locator("#line").inputValue(), "");

  const bookmark = page.getByRole("button", {name:/^(Add|Remove) bookmark$/});
  const copy = page.getByRole("button", {name:"Copy bookmarks", exact:true, includeHidden:true});
  await page.evaluate(() => {
    window.copied = [];
    Object.defineProperty(navigator, "clipboard", {value:{writeText:async text => {
      if (window.blockCopy) throw new Error("Clipboard denied");
      window.copied.push(text);
      if (window.delayCopy) await new Promise(resolve => window.finishCopy = resolve);
    }}});
  });
  const long = "<b>"+"🐉".repeat(58);
  await update([[], ["red  ", "door"], [long]], 3);
  await open();
  await press("Control+b");
  await press("ArrowUp");
  await press("Control+b");
  await press("ArrowUp");
  await press("Control+b");
  const choices = list.locator("option");
  assert.deepEqual(await choices.allTextContents(), [
    "Jump to bookmark (3)", "Line 1. Blank line", "Line 2. red door",
    "Line 3. <b>"+"🐉".repeat(57)+"…"
  ]);
  assert.equal(await list.locator("b").count(),0);
  assert.ok(await list.evaluate(el=>el.offsetWidth<=el.closest("section").clientWidth));
  assert.deepEqual(await page.evaluate(() => window.copied), []);
  await copy.click();
  assert.match(await status.textContent(), /^Copied 3 lines/);
  assert.deepEqual(await page.evaluate(() => window.copied), ["\nred  door\n"+long]);
  await list.selectOption("2");
  assert.equal(await status.textContent(),"Bookmarked. Line 3. "+long);
  assert.ok(await bookmark.evaluate(el=>el===document.activeElement));
  await list.selectOption("0");
  assert.match(await status.textContent(),/Line 1. Blank line/);
  await update([["red  door"], [long]],3);
  assert.equal(await choices.count(),3);
  await update([["red  door"], ["replacement"]],3);
  assert.deepEqual(await choices.allTextContents(),["Jump to bookmark (1)", "Line 2. red door"]);
  await page.evaluate(() => window.blockCopy = true);
  await copy.click();
  assert.match(await status.textContent(), /^Could not copy/);
  await page.evaluate(() => window.blockCopy = false);
  await page.getByRole("button",{name:"Clear bookmarks"}).click();
  assert.ok(await copy.isDisabled());
  assert.ok(await copy.isHidden());
  assert.ok(await bookmark.evaluate(el=>el===document.activeElement));
  assert.equal(await choices.count(),1);
  await press("Escape");
  await closed();

  const entries = [["one"],["two"],["three"]];
  await update(entries, 3);
  await open();
  await press("Control+b");
  assert.equal(await bookmark.getAttribute("aria-label"),"Remove bookmark");
  await press("ArrowUp");
  await press("ArrowUp");
  await bookmark.click();
  await press("Escape");
  await closed();
  await update([...entries,["four"]], 4);
  await open();
  assert.equal(await choices.count(),3);
  await press("F2");
  assert.equal(await status.textContent(), "Wrapped. Bookmarked. Line 1. one");
  await press("Shift+F2");
  assert.equal(await status.textContent(), "Wrapped. Bookmarked. Line 3. three");
  await press("Control+b");
  assert.equal(await status.textContent(), "Bookmark removed. Line 3. three");
  await page.getByRole("button", {name:"Previous bookmark"}).click();
  assert.match(await status.textContent(), /Bookmarked. Line 1/);
  await update([["reused"],["two"],["three"],["four"]],4);
  assert.equal(await bookmark.getAttribute("aria-label"),"Add bookmark");
  await press("F2");
  assert.match(await status.textContent(), /^No bookmarks/);
  await bookmark.click();
  await update([["three"],["four"]],4);
  await press("F2");
  assert.match(await status.textContent(), /^No bookmarks/);
  await bookmark.click();
  await page.getByRole("button", {name:"Clear bookmarks"}).click();
  await press("F2");
  assert.match(await status.textContent(), /^No bookmarks/);
  await press("Escape");

  await update([["last visible"]], 1);
  await open();
  await bookmark.click();
  await page.evaluate(() => window.delayCopy = true);
  await copy.click();
  await update([["hidden"]], 1, {secret:true});
  await page.evaluate(() => window.finishCopy());
  await closed();
  assert.ok(await copy.isDisabled());
  assert.deepEqual(await page.evaluate(() => window.copied), ["\nred  door\n"+long, "last visible"]);

  for (const change of [{secret:true}, {connected:false}, {profileGeneration:2}, {host:"other"}, {replay:{}}, {scrollTotal:1}]) {
    await update([["sensitive"]], 1, {scrollTotal:2});
    await open();
    await press("F2");
    assert.match(await status.textContent(), /^No bookmarks/);
    await bookmark.click();
    await find.click();
    await query.fill("sensitive");
    await press("Enter");
    assert.match(await status.textContent(), /Match 1 of 1/);
    await update([["sensitive"]], 1, {scrollTotal:2, ...change});
    await closed();
    assert.equal(await toggle.isDisabled(), !!change.secret || change.connected === false);
  }
  await update(rows, 104);
  await open();
  await go.click();
  await number.fill("101");
  await update(rows.slice(1),104);
  await press("Enter");
  assert.match(await status.textContent(), /102 to 104.*Line 104/);
  await update(rows,104,{secret:true});
  await closed();
  await update([["ready"]], 1);
  await open();
  await press("Control+f");
  await query.fill("private");
  await press("Enter");
  await page.locator("#line").focus();
  await closed();
  const input = page.locator("#line");
  await input.fill("untouched");
  const key = reviewKey=>({display:{interface:{reviewKey}}});
  for (const [setting, combo, other] of [["f7","F7","Control+F7"],["ctrlf7","Control+F7","F7"]]) {
    await update([["review"]],1,key(setting));
    await input.press(other);
    await closed();
    await input.evaluate(el=>el.addEventListener("keydown",e=>e.key==="F7" && e.preventDefault()));
    await input.press(combo);
    await closed();
    await input.evaluate(el=>el.replaceWith(el.cloneNode()));
    await input.press(combo);
    assert.equal(await status.textContent(),"Line 1. review");
    await press("Escape");
    await closed();
    assert.equal(await input.inputValue(),"untouched");
    await update([["private"]],1,{secret:true,...key(setting)});
    await input.press(combo);
    await closed();
  }
  // For the eye: the line without its number, where it is, and what just happened.
  const line = page.locator("#review-line"), place = page.locator(".review-head span"), note = page.locator("#review-note");
  await update(rows, 104);
  await open();
  assert.equal(await line.textContent(),"last");
  assert.equal(await place.textContent(),"Line 104 of 104");
  await press("Control+b");
  assert.equal(await place.textContent(),"Line 104 of 104 · bookmarked");
  await press("Control+b");
  assert.equal(await note.textContent(),"Bookmark removed.");
  await press("Home");
  assert.equal(await line.textContent(),"red door");
  assert.equal(await note.textContent(),"");
  assert.equal(await page.getByRole("button",{name:"Next paragraph"}).innerText(),"NextCtrl+↓");
  assert.ok(await page.locator("#review-more").isHidden());
  await press("Escape");
  await closed();
  assert.equal(await line.textContent(),"");

  // A small window has one row of buttons. The others are behind More, their keys work.
  const more = page.locator("#review-more"), panel = page.locator("#console-review");
  for (const [width, height] of [[360,640],[320,568],[800,360]]) {
    await page.setViewportSize({width,height});
    await update(rows, 104);
    await open();
    assert.ok(await find.isHidden());
    const box = await panel.boundingBox();
    assert.ok(box.height <= 140 && box.x >= 0 && box.x + box.width <= width, JSON.stringify([width,height,box]));
    for (const [combo, field] of [["Control+f",query],["Control+g",number]]) {
      await press(combo);
      assert.ok(await field.evaluate(el=>el===document.activeElement));
      await press("Escape");
      assert.ok(await panel.isVisible());
      assert.ok(await more.evaluate(el=>el===document.activeElement));
    }
    await more.click();
    assert.equal(await more.getAttribute("aria-expanded"),"true");
    await page.getByRole("button",{name:"Previous paragraph"}).click();
    await update([[long]], 104);
    await bookmark.click();
    assert.ok(await panel.evaluate(el=>el.scrollWidth<=el.clientWidth));
    await page.getByRole("button",{name:"Clear bookmarks"}).click();
    await more.click();
    assert.ok(await find.isHidden());
    await press("Escape");
    await closed();
  }

  // In screen reader mode the key opens the text field instead.
  await update([["review"]],1,key("f7"));
  await page.evaluate(() => window.reading = true);
  await input.press("F7");
  await closed();
  assert.equal(await page.evaluate(() => window.reviews),1);
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
}
