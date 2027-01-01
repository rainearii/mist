// A note is formatted while it is written, and the signs show only at the cursor.
import assert from "node:assert/strict";
import fs from "node:fs";
import { bar, shot, start, status, words } from "./notepad-kit.mjs";

const kit = await start();
try {
  const page = await kit.visit(), note = page.locator("#notepad-note"), key = name => page.keyboard.press(name);
  const type = value => page.keyboard.type(value);
  const saved = () => fs.readFileSync(kit.file("notes.txt"),"utf8");
  const has = async (value,why) => assert.equal(await words(page),value,why);
  /** What the player sees: the lines without the hidden signs. */
  const seen = () => note.evaluate(note => [...note.children].filter(row => row.checkVisibility()).map(row => {
    const walk = document.createTreeWalker(row,NodeFilter.SHOW_TEXT), out = [];
    for (let node; (node = walk.nextNode());) if (node.parentElement.checkVisibility()) out.push(node.textContent);
    return out.join("");
  }));
  /** Puts the cursor after `count` characters of a line. */
  const go = async (line,count = 0) => {
    await key("Control+Home");
    await note.evaluate((note,[line,count]) => {
      const walk = document.createTreeWalker(note.children[line],NodeFilter.SHOW_TEXT);
      for (let node, left = count; (node = walk.nextNode()); left -= node.length)
        if (left <= node.length) return getSelection().collapse(node,left);
      getSelection().collapse(note.children[line],0);
    },[line,count]);
    await page.waitForTimeout(60);
  };
  const all = async value => { await note.fill(value); await has(value); };
  const paste = async value => { await page.evaluate(value => navigator.clipboard.writeText(value),value); await key("Control+v"); };
  await key("Alt+n");
  await page.waitForSelector("#notepad-note:focus:not([aria-readonly=true])");
  assert.deepEqual(await page.locator("#notepad-acts button:visible").evaluateAll(all => all.map(b => [b.ariaLabel,b.title,b.innerText])),
    [["Formatting","How to format a note","Aa"],["Find","Find",""]],"icons with names, and one view, so no buttons for it");

  // Written from the keyboard, letter by letter.
  await type("Ask **Mara** now");
  await has("Ask **Mara** now");
  assert.equal(await note.locator("strong").innerText(),"Mara");
  assert.deepEqual(await seen(),["Ask Mara now"]);
  await go(0,8);
  assert.deepEqual(await seen(),["Ask **Mara** now"],"the signs show at the cursor");
  await type("ri");
  await has("Ask **Marira** now");
  await go(0,1);
  assert.deepEqual(await seen(),["Ask Marira now"],"and go when it leaves");
  // Only the part that is written shows its signs.
  await all("**one** and *two* and `three`");
  await go(0,4);
  assert.deepEqual(await seen(),["**one** and two and three"]);
  // Walking there with the arrows does the same, and no key is lost on the way.
  await go(0,10);
  for (const [now,why] of [["one and two and three","a letter before it"],["one and *two* and three","at its first sign"],["one and *two* and three","behind the sign"]]) {
    await key("ArrowRight");
    await page.waitForTimeout(60);
    assert.deepEqual(await seen(),[now],why);
  }
  await type("X");
  await has("**one** and *Xtwo* and `three`");
  await key("Escape");
  await page.waitForSelector("#notepad",{state:"hidden"});
  await key("Alt+n");
  await page.waitForSelector("#notepad-note:focus");
  await page.focus("#line");
  assert.deepEqual(await seen(),["one and Xtwo and three"],"no signs while the keyboard is elsewhere");
  assert.equal(saved(),"**one** and *Xtwo* and `three`");
  await note.focus();

  // A table stays a table while a cell is written.
  const table = ["Colors","","| Theme | Text | Accent |","| --- | :---: | ---: |","| Dark | #eee | |","| Light | a \\| b | `#111` |","after"];
  await all(table.join("\n"));
  await go(6,2);
  assert.deepEqual(await seen(),["Colors","","ThemeTextAccent","Dark#eee ","Lighta \\| b#111","after"]);
  const columns = () => note.evaluate(note => [...note.querySelectorAll(".head,.row")].map(row => [...row.querySelectorAll(".cell")].map(cell => Math.round(cell.getBoundingClientRect().left))));
  const [head,...rows] = await columns();
  assert.equal(head.length,3);
  for (const row of rows) assert.deepEqual(row,head,"the columns line up");
  assert.deepEqual(await note.locator(".row").first().locator(".cell").evaluateAll(all => all.map(cell => cell.style.textAlign)),["","center","right"]);
  await shot(page,"notes-table");
  await go(4,6);
  assert.deepEqual(await seen(),["Colors","","ThemeTextAccent","| Dark | #eee | |","Lighta \\| b#111","after"],"only the row of the cursor shows its bars");
  await type("er");
  await has(table.join("\n").replace("Dark","Darker"));
  const [first,second] = await columns();
  assert.deepEqual(second,first);
  await shot(page,"notes-table-cell");
  await go(2,3);
  assert.ok((await seen()).includes(table[3]),"the line under the head shows with it");
  // Clicks land in the cell they point at.
  await note.locator(".row .cell").nth(4).click();
  await type("!");
  assert.match((await words(page)).split("\n")[5],/a.*!.*b|!a|b!/);

  // Headings, lists, lines and code.
  const page2 = ["# Today","## Part","- milk","  - [ ] ask **Mara**","2. two","---","```lua","a **b** | c","","```","_x_ snake_case_"];
  await all(page2.join("\n"));
  await go(10,8);
  assert.deepEqual(await seen(),["Today","Part","milk","ask Mara","2. two","","a **b** | c","","x snake_case_"]);
  const size = n => note.locator(n).evaluate(e => parseFloat(getComputedStyle(e).fontSize));
  assert.ok(await size(".h1") > await size(".h2") && await size(".h2") > await size(".item >> nth=0"));
  await shot(page,"notes-live");
  await go(7,3);
  assert.deepEqual((await seen()).slice(6,10),["```lua","a **b** | c","","```"],"a block of code shows its fences inside");
  await go(0,4);
  assert.equal((await seen())[0],"# Today");

  // Lines are cut and joined one character at a time, also beside hidden signs.
  await all("one\n**two**\n\n- three");
  await go(1,0);
  await key("Backspace");
  await has("one**two**\n\n- three");
  await key("Enter");
  await has("one\n**two**\n\n- three");
  await go(1,7);
  await key("Delete");
  await has("one\n**two**\n- three");
  await key("Delete");
  await has("one\n**two**- three");
  await key("Backspace");
  await has("one\n**two*- three");
  // Whole words, and nothing beyond the line.
  await all("alpha beta\ngamma");
  await key("Control+Home");
  await key("End");
  await key("Control+Backspace");
  await has("alpha \ngamma");
  await go(1,0);
  await key("Control+Backspace");
  await has("alpha gamma");
  await all("alpha\n  gamma");
  await go(1,2);
  await key("Control+Backspace");
  await has("alpha\ngamma");
  // Characters of more than one unit go whole.
  await all("a👍🏽");
  await key("End");
  await key("Backspace");
  assert.ok(["a","a👍"].includes(await words(page)),"no half characters: "+JSON.stringify(await words(page)));

  // Undo goes word by word, forgets nothing, and is of one note only.
  await all("start");
  await key("Control+End");
  await type(" new words");
  await key("Control+z");
  await has("start new ");
  await key("Control+z");
  await key("Control+z");
  await has("start");
  await key("Control+y");
  await key("Control+Shift+z");
  await has("start new ");
  await key("Control+a");
  await key("Delete");
  await has("");
  assert.ok(await note.evaluate(note => getComputedStyle(note,"::before").content.includes("Notes for this game")));
  await key("Control+z");
  await has("start new ");

  // Copying gives the signs too, and pasting takes words only.
  await all("a **b** c\n| x | y |\n| - | - |");
  await key("Control+a");
  await key("Control+c");
  assert.equal(await page.evaluate(() => navigator.clipboard.readText()),"a **b** c\n| x | y |\n| - | - |");
  await key("Control+x");
  await has("");
  await paste("one\r\n**two**\n");
  await has("one\n**two**\n");
  await page.evaluate(() => navigator.clipboard.write([new ClipboardItem({"text/html":new Blob(["<b onclick=x>bold</b><img src=x>"],{type:"text/html"}),"text/plain":new Blob(["bold"],{type:"text/plain"})})]));
  await key("Control+v");
  await has("one\n**two**\nbold");
  assert.equal(await note.locator("img,b").count(),0);
  await key("Control+b");
  await has("one\n**two**\nbold","a formatting key of the browser changes nothing");

  // Words that are composed, as on phones and in Chinese or Japanese.
  await all("ab\n**cd**");
  await go(1,4);
  const browser = await page.context().newCDPSession(page);
  for (const text of ["に","にほ","日本"]) await browser.send("Input.imeSetComposition",{text,selectionStart:text.length,selectionEnd:text.length});
  await browser.send("Input.insertText",{text:"日本"});
  await has("ab\n**cd日本**");
  assert.equal(await note.locator("strong").innerText().then(text => text.replaceAll("*","")),"cd日本");
  await type("!");
  await has("ab\n**cd日本!**");
  await all("");
  await browser.send("Input.imeSetComposition",{text:"é",selectionStart:1,selectionEnd:1});
  await browser.send("Input.insertText",{text:"é"});
  await has("é","composed in an empty note");
  await key("Control+z");
  await has("");

  // One bar at the top, whole in a narrow window too. The corner still sizes the notepad.
  for (const width of [560,461,460,288]) await bar(page,width);
  assert.equal(await page.locator("#notepad-acts svg:visible").count(),1,"icons where there is little room");
  await shot(page,"notes-narrow");
  assert.equal(await page.locator("#notepad-acts").getByRole("button",{name:"Formatting"}).count(),1);
  await bar(page,500);
  const box = await page.locator("#notepad").boundingBox();
  await page.mouse.move(box.x+box.width-4,box.y+box.height-4);
  await page.mouse.down();
  await page.mouse.move(box.x+box.width-64,box.y+box.height+36,{steps:4});
  await page.mouse.up();
  const sized = await page.locator("#notepad").boundingBox();
  assert.ok(Math.abs(sized.width-box.width+60) < 4 && Math.abs(sized.height-box.height-40) < 4,"the corner sizes it: "+JSON.stringify([box,sized]));
  await note.focus();

  // The explanation opens beside the note, and Escape closes it first.
  await page.click("#notepad-help");
  assert.match(await page.innerText("#notepad-guide"),/\| --- \| --- \|/);
  assert.equal(await page.getAttribute("#notepad-help","aria-expanded"),"true");
  await shot(page,"notes-guide");
  await key("Escape");
  assert.ok(await page.isHidden("#notepad-guide") && await page.isVisible("#notepad-note"));
  await page.waitForSelector("#notepad-help:focus");
  await note.focus();

  // Boxes and links.
  await all("- [ ] milk\nSee [the map](https://example.com/map)");
  await page.locator("#line").focus();
  await note.locator("input").click();
  await kit.until(async () => (await words(page)).startsWith("- [x]"),"ticked");
  await has("- [x] milk\nSee [the map](https://example.com/map)");
  assert.ok(await note.locator("input").isChecked());
  await page.evaluate(() => { window.opened = []; HTMLAnchorElement.prototype.click = function() { opened.push([this.href,this.target,this.rel]); }; });
  await note.locator("a").click();
  const link = ["https://example.com/map","_blank","noopener noreferrer"];
  assert.deepEqual(await page.evaluate(() => opened),[link]);
  await note.focus();
  await go(1,8);
  assert.deepEqual((await seen())[1],"See [the map](https://example.com/map)");
  await note.locator("a").click();
  assert.equal(await page.evaluate(() => opened.length),1,"a link being written is not opened by a click");
  await key("Control+Enter");
  assert.deepEqual(await page.evaluate(() => opened),[link,link]);
  await go(0,8);
  await key("Control+Enter");
  assert.match(await words(page),/^- \[ \] milk/);

  // With Find open the note can still be written: the cursor stays where it is.
  await all("mara one\nmara two");
  await key("Control+f");
  await type("mara");
  assert.equal(await page.innerText("#notepad-found"),"1 of 2");
  await note.focus();
  await key("Control+End");
  await type(" mara");
  await has("mara one\nmara two mara");
  assert.equal(await page.innerText("#notepad-found"),"1 of 3");
  await key("Escape");

  // One save for a whole sentence, a moment after the last letter.
  await status(page,"Saved");
  await page.evaluate(() => {
    window.saves = 0;
    const send = window.fetch;
    window.fetch = (url,options) => { if (url === "/notepad" && JSON.parse(options.body).do === "save") saves++; return send(url,options); };
  });
  await page.keyboard.type(" and a sentence",{delay:130});
  await page.waitForTimeout(1200);
  assert.equal(await page.evaluate(() => saves),0,"no save between two words");
  await kit.until(() => saved().endsWith("a sentence"),"saved after a pause");
  assert.equal(await page.evaluate(() => saves),1);

  // A long note stays plain, whole and quick, and one that grows long changes without losing the cursor.
  const long = "**line**\n".repeat(4100);
  await key("Control+a");
  await paste(long);
  await page.waitForSelector("#notepad-text:focus");
  assert.equal(await page.inputValue("#notepad-text"),long);
  assert.ok(await note.isHidden());
  await page.keyboard.type("end");
  assert.equal(await page.inputValue("#notepad-text"),long+"end");
  assert.deepEqual(kit.errors,[]);
  assert.equal(kit.received,"","nothing of this reached the game");
  console.log("Notes formatted while written: PASS");
} finally {
  await kit.end();
}
