// What the player wrote stays as it was written: signs without words, composed words, and tabs that load or close.
import assert from "node:assert/strict";
import fs from "node:fs";
import { setTimeout as pause } from "node:timers/promises";
import { start, status, words } from "./notepad-kit.mjs";

const kit = await start(`
function open(name,text) mistOpenText(name,text,function(now) local f = io.open(getMudletHomeDir().."/"..name,"w") f:write(now) f:close() end) end
tempAlias("^oa$",function() open("A.lua","text of A") end)
tempAlias("^ob$",function() open("B.lua","text of B") end)
tempAlias("^oc$",function() open("C.lua","") end)
`);
const wanted = (process.env.PARTS ?? "signs,all,compose,load,texts,long,close").split(",");
const part = async (name,run) => { if (wanted.includes(name)) await run(); };
try {
  let page = await kit.visit();
  const key = name => page.keyboard.press(name), saved = () => fs.existsSync(kit.file("notes.txt")) ? fs.readFileSync(kit.file("notes.txt"),"utf8") : "";
  const paste = async value => { await page.evaluate(value => navigator.clipboard.writeText(value),value); await key("Control+v"); };
  const fresh = async value => { await key("Control+a"); await key("Delete"); await paste(value); assert.equal(await words(page),value); };
  const store = async (value,why) => {
    assert.equal(await words(page),value,why);
    await key("Control+s");
    await kit.until(() => saved() === value,why);
  };
  const ready = () => page.waitForSelector("#notepad-note:focus:not([aria-readonly=true])");
  await key("Alt+n");
  await ready();

  await part("signs",async () => {
    for (const value of ["Name: ____ and more","rated ***** good","a ___ b","Gate ***","x **** y","`` ` ``","[[](http://a.b) tail","| a ____ | b |"]) {
      await key("Control+a");
      await key("Delete");
      await page.keyboard.type(value);
      await store(value,"typed: "+value);
    }
    // Any mix of signs holds the whole text, and nothing else.
    const bad = await page.evaluate(() => {
      const signs = ["*","**","_","__","`","|","[","](http://a.b)","#"," ","\n","a","é","- ","http://x.y","\\"], bad = [];
      let seed = 7;
      const roll = most => (seed = seed*48271%2147483647)%most;
      const root = document.body.appendChild(document.createElement("div")), editor = new NoteEditor.Editor(root,() => {});
      for (let i = 0; i < 4000; i++) {
        const value = Array.from({length:1+roll(14)},() => signs[roll(signs.length)]).join("");
        editor.set(value,[0,0],{done:[],undone:[]});
        if ([...root.children].map(row => row.textContent).join("\n") !== value) bad.push(value);
      }
      root.remove();
      return bad;
    });
    assert.deepEqual(bad.slice(0,5),[],bad.length+" notes changed");
  });

  await part("all",async () => {
    for (const value of ["# Title\ntext **b**","# Title","**bold** and more","[map](https://e.com)\n- one\n**end**"]) {
      await fresh(value);
      await key("Control+a");
      await key("Control+c");
      assert.equal(await page.evaluate(() => navigator.clipboard.readText()),value,"all of it is copied");
      await page.keyboard.type("X");
      assert.equal(await words(page),"X","and replaced");
    }
    // So are lines chosen with the arrows or the mouse, which cannot reach the hidden signs.
    await fresh("# Title\ntext **b**");
    await key("Control+Home");
    await key("Control+Shift+End");
    await pause(60);
    await key("Control+c");
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()),"# Title\ntext **b**");
    // A part of a line is only that part. Home goes to the T.
    await fresh("# Title\nsecond");
    await key("Control+Home");
    for (let i = 0; i < 4; i++) await key("ArrowRight");
    await key("Shift+ArrowDown");
    await key("Control+c");
    assert.match(await page.evaluate(() => navigator.clipboard.readText()),/^e\n/);
  });

  await part("compose",async () => {
    // As the keyboards of phones, and those for Japanese, write.
    const cdp = await page.context().newCDPSession(page);
    const compose = async text => {
      for (let i = 1; i <= text.length; i++) await cdp.send("Input.imeSetComposition",{text:text.slice(0,i),selectionStart:i,selectionEnd:i});
      await cdp.send("Input.insertText",{text});
    };
    await fresh("Mira: _____ here\nnext");
    await key("ArrowUp");
    await key("End");
    await compose(" zz");
    await store("Mira: _____ here zz\nnext","beside signs without words");
    await fresh("first\n[map](https://e.com/long) and **bold** end");
    await key("Control+Home");
    await key("End");
    await key("Shift+ArrowRight");
    await compose("ni");
    await store("firstni[map](https://e.com/long) and **bold** end","over a line break");
    await key("Control+z");
    await key("Control+z");
    assert.equal(await words(page),"first\n[map](https://e.com/long) and **bold** end","and back");
  });

  await part("load",async () => {
    // The tab opens again while the player already writes in it.
    await fresh("base");
    await key("Control+s");
    await status(page,"Saved");
    await page.route("**/notepad",async route => {
      if (route.request().postData().includes('"read"')) await pause(500);
      await route.continue().catch(() => {});
    });
    const answer = page.waitForResponse(reply => reply.request().postData()?.includes('"read"'));
    await page.locator("#notepad-tabs [role=tab]").first().click();
    await page.locator("#notepad-note").focus();
    await key("Control+End");
    await page.keyboard.type(" typed");
    await answer;
    await pause(100);
    await page.unroute("**/notepad");
    await store("base typed","words written while it opens");
  });

  await part("texts",async () => {
    const line = page.locator("#line"), command = async value => { await line.fill(value); await line.press("Enter"); };
    const text = page.locator("#notepad-text"), shows = value => kit.until(async () => await text.isVisible() && await text.inputValue() === value,value);
    await key("Escape");
    await command("oa");
    await shows("text of A");
    await page.focus("#line");
    await command("ob");
    await shows("text of B");
    await page.click("#notepad-close");
    await page.waitForSelector("#notepad",{state:"hidden"});
    // The field still holds B as A opens again.
    await command("oa");
    await shows("text of A");
    await page.click("#notepad-save");
    await kit.until(() => fs.existsSync(kit.file("A.lua")) && fs.readFileSync(kit.file("A.lua"),"utf8"),"A saved");
    assert.equal(fs.readFileSync(kit.file("A.lua"),"utf8"),"text of A");
    // An empty text takes what is written in it.
    await page.focus("#line");
    await command("oc");
    await page.waitForSelector('#notepad-tabs [aria-selected=true]:has-text("C.lua")');
    await page.waitForSelector("#notepad-text:not([readonly])");
    await text.focus();
    await key("Control+End");
    await page.keyboard.type("new");
    await page.click("#notepad-save");
    await kit.until(() => fs.existsSync(kit.file("C.lua")) && fs.readFileSync(kit.file("C.lua"),"utf8") === "new","C saved");
    await page.locator("#notepad-tabs [role=tab]").first().click();
    await ready();
  });

  await part("long",async () => {
    // A long note uses the same plain field as the texts of packages.
    const long = "private\n".repeat(4100);
    await page.fill("#line","ob");
    await page.press("#line","Enter");
    await kit.until(async () => await page.inputValue("#notepad-text") === "text of B","B");
    await page.locator("#notepad-tabs [role=tab]").first().click();
    await ready();
    await key("Control+a");
    await paste(long);
    await page.waitForSelector("#notepad-text:focus");
    await key("Control+s");
    await kit.until(() => saved() === long,"saved");
    await key("Escape");
    await page.waitForSelector("#notepad",{state:"hidden"});
    await page.fill("#line","ob");
    await page.press("#line","Enter");
    await kit.until(async () => await page.inputValue("#notepad-text") === "text of B","B, not the private note");
    await page.click("#notepad-save");
    await kit.until(() => fs.existsSync(kit.file("B.lua")) && fs.readFileSync(kit.file("B.lua"),"utf8"),"B saved");
    assert.equal(fs.readFileSync(kit.file("B.lua"),"utf8"),"text of B");
    // Shortened and opened again it is formatted, with the words it has now.
    await page.locator("#notepad-tabs [role=tab]").first().click();
    await kit.until(async () => await page.inputValue("#notepad-text") === long,"the note again");
    await page.fill("#notepad-text","**short**");
    await key("Control+s");
    await kit.until(() => saved() === "**short**","short");
    await key("Escape");
    await page.waitForSelector("#notepad",{state:"hidden"});
    await key("Alt+n");
    await ready();
    assert.equal(await words(page),"**short**");
  });

  await part("close",async () => {
    await fresh("start");
    await key("Control+s");
    await kit.until(() => saved() === "start","saved");
    await page.route("**/notepad",async route => {
      await pause(route.request().postData().includes("LAST") ? 0 : 1000);
      await route.continue().catch(() => {});
    });
    await page.keyboard.type(" first");
    await key("Control+s");
    await page.keyboard.type(" LAST");
    // The save of the first word is still on its way.
    await page.evaluate(() => dispatchEvent(new Event("pagehide")));
    await pause(500);
    assert.equal(saved(),"start first LAST","the last words");
    await pause(900);
    assert.equal(saved(),"start first LAST","and a late answer does not take them back");
  });
  assert.deepEqual(kit.errors,[]);
  console.log("Notes keep what was written: PASS");
} finally {
  await kit.end();
}
