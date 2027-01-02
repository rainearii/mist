import assert from "node:assert/strict";
import { once } from "node:events";
import net from "node:net";
import { start, windowed } from "./notepad-kit.mjs";
import { files, play } from "../tools/edit-game.mjs";

// What can go wrong between the keyboard, the page and the answers of a game or a script. Each part has a game of
// its own. PARTS=name,... runs only these.
const { status, tabs } = windowed("files"), text = "#files-text", door = "/hall/door.lua", hello = "/hall/greeting.txt";
const only = process.env.PARTS?.split(","), failed = [], waiting = [];
function part(name,run,lua = "",size) {
  if (only && !only.includes(name)) return;
  waiting.push(async () => {
    const all = files(), log = [], c = {all,log,dialogs:[],answers:[]};
    const kit = c.kit = await start(lua,size,socket => { c.game = play(socket,all,(name,body) => log.push([name,body])); });
    c.visit = async ({desktop} = {}) => {
      const page = await kit.visit(desktop && (() => { window.__TAURI_INTERNALS__ ??= {invoke:async () => null}; }));
      page.on("dialog",dialog => {
        if (dialog.type() === "beforeunload") return void dialog.accept();
        c.dialogs.push(dialog.message());
        void (c.answers.shift() ? dialog.accept() : dialog.dismiss());
      });
      return page;
    };
    c.saves = () => log.filter(([name]) => name === "Client.Edit.Save").map(([,body]) => body);
    c.ready = (page,value) => page.waitForFunction(value => {
      const text = document.getElementById("files-text");
      return text.value === value && !text.readOnly && !text.closest("[hidden]");
    },value);
    // The test answers the saves itself, not the game of the kit.
    c.swallow = () => {
      const write = kit.socket.write.bind(kit.socket);
      kit.socket.write = (data,...rest) => /no longer open|does not exist/.test(data) || write(data,...rest);
    };
    /** Sends several messages in one piece, so that the page sees only the end of it. */
    c.together = async send => {
      const {socket} = kit, write = socket.write, all = [];
      socket.write = data => { all.push(Buffer.from(data)); return true; };
      send();
      socket.write = write;
      write.call(socket,Buffer.concat(all));
    };
    c.supports = () => log.filter(([name]) => name === "Core.Supports.Set").length;
    try {
      const page = await c.visit();
      if (!lua) await kit.until(() => c.supports(),"announced");
      await run(page,c);
      assert.deepEqual(kit.errors,[]);
      console.log("ok",name);
    } catch (error) {
      failed.push(name);
      console.log("FAIL",name,error);
    } finally { await kit.end(); }
  });
}
const active = page => page.evaluate(() => document.activeElement.id);

// Somebody who writes in Files goes on there when the connection comes and goes. Nothing of it reaches the game.
part("hiccup",async (page,c) => {
  c.game.edit(door);
  await c.ready(page,c.all.get(door).text);
  await page.focus(text);
  let fail = true;
  await page.route("**/state",route => fail ? route.abort() : route.continue());
  c.game.say("Something happens.");
  await page.waitForTimeout(1200);
  fail = false;
  await page.waitForSelector("#line:enabled");
  await page.waitForTimeout(300);
  assert.equal(await active(page),"files-text");
  c.kit.socket.destroy();
  await page.waitForFunction(() => /onnection ended/.test(document.getElementById("files-status").textContent+document.getElementById("files-message").textContent));
  await page.waitForTimeout(300);
  assert.equal(await active(page),"files-text");
  const again = async () => {
    const before = c.supports();
    await page.evaluate(() => document.getElementById("reconnect").click());
    await c.kit.until(() => c.supports() > before,"connected again");
    await page.waitForSelector("#line:enabled");
    await page.waitForTimeout(500);
  };
  await again();
  assert.equal(await active(page),"files-text");
  // A note is no different.
  await page.click("#files-close");
  await page.evaluate(() => document.getElementById("notepad-open").click());
  await page.click("#notepad-note");
  c.kit.socket.destroy();
  await page.waitForTimeout(300);
  await again();
  assert.ok(await page.evaluate(() => !!document.activeElement.closest("#notepad")));
});

// A slow link: the next command has begun before the file is there.
part("slow",async (page,c) => {
  await page.route("**/notepad",async route => { await new Promise(r => setTimeout(r,500)); await route.continue(); });
  await page.focus("#line");
  c.game.edit(door);
  await page.waitForSelector("#files:not([hidden])");
  await page.keyboard.type("tell bob my ");
  await c.ready(page,c.all.get(door).text);
  await page.waitForTimeout(200);
  await page.keyboard.type("secret");
  assert.equal(await page.inputValue("#line"),"tell bob my secret");
  assert.equal(await page.inputValue(text),c.all.get(door).text);
});

// The same file with the same words on another game is another file.
part("server",async (page,c) => {
  const all = files();
  let other;
  const second = net.createServer(socket => { other = play(socket,all); }).listen(0,"127.0.0.1");
  await once(second,"listening");
  try {
    c.game.say("SWITCH "+second.address().port);
    c.game.edit(door);
    await c.ready(page,c.all.get(door).text);
    await page.fill(text,"words for the first game");
    c.game.say("GO");
    await c.kit.until(() => other,"the second game");
    await page.waitForFunction(() => /onnection/.test(document.getElementById("files-message").textContent));
    await c.kit.until(async () => (other.edit(door),(await tabs(page)).length === 2),"two tabs");
    await page.click('#files-tabs [role=tab]:has-text("door.lua") >> nth=1');
    await c.ready(page,all.get(door).text);
    await page.click('#files-tabs [role=tab]:has-text("door.lua") >> nth=0');
    await page.waitForFunction(() => document.getElementById("files-text").value === "words for the first game");
    await page.click("#files-save");
    await page.waitForTimeout(300);
    assert.notEqual(all.get(door).text,"words for the first game");
  } finally { second.close(); }
},`tempRegexTrigger("^SWITCH (\\\\d+)", function() port = tonumber(matches[2]) end)
tempRegexTrigger("^GO$", function() connectToServer("127.0.0.1", port) reconnect() end)`);

// A game that opens the text again before it answers the save.
part("again",async (page,c) => {
  const open = (words,version) => c.game.send("Open",{id:"x",title:"/a/one.txt",text:words,version});
  open("old","1");
  await c.ready(page,"old");
  await page.fill(text,"mine");
  // The example game does not know this text, and would say so.
  const write = c.kit.socket.write;
  c.kit.socket.write = function(data,...rest) { return data.includes?.("no longer open") ? true : write.call(this,data,...rest); };
  // Once for the connection without encryption.
  c.answers = [true];
  await page.click("#files-save");
  await c.kit.until(() => c.saves().length === 1,"sent");
  c.dialogs.length = 0;
  open("MINE","2");
  await page.waitForTimeout(200);
  c.game.send("Saved",{id:"x",version:"2"});
  await c.ready(page,"MINE");
  await status(page,"Saved");
  assert.deepEqual(await tabs(page),["one.txt"]);
  await page.fill(text,"more");
  await page.click("#files-save");
  await c.kit.until(() => c.saves().length === 2,"nothing waits");
  assert.equal(c.saves()[1].version,"2");
  // Words written meanwhile do not go over the game's own unseen.
  await page.fill(text,"more and more");
  open("MORE","3");
  c.game.send("Saved",{id:"x",version:"3"});
  await status(page,"Saved, and changed since");
  assert.equal(await page.inputValue(text),"more and more");
  await page.click("#files-save");
  await c.kit.until(() => c.dialogs.length === 1,"asked");
  assert.match(c.dialogs[0],/newer one/);
  assert.equal(c.saves().length,2);
  // An open that fails ends the tab, as the game has forgotten it.
  c.log.length = 0;
  c.game.send("Open",{id:"x",title:"/a/one.txt",text:"x",part:2,parts:3});
  await status(page,"The game closed this text");
  assert.ok(c.log.some(([name]) => name === "Client.Edit.Close"));
  // Good news without a line is no problem, and a problem stays until the next answer.
  c.game.send("Open",{id:"y",title:"/a/two.c",text:"1\n2\n3",version:"1",actions:[{name:"l",label:"Load"}]});
  // It does not come in front of somebody who has just written.
  await page.click('#files-tabs [role=tab]:has-text("two.c")');
  await c.ready(page,"1\n2\n3");
  await page.click("#files-actions button");
  c.game.send("Done",{id:"y",message:"The room was loaded into the game."});
  await page.waitForFunction(() => /room was loaded/.test(document.getElementById("files-status").textContent));
  await page.click("#files-actions button");
  c.game.send("Done",{id:"y",message:"Missing ; here",line:2});
  await page.waitForSelector("#files-message button");
  await page.focus(text);
  await page.keyboard.type("x");
  assert.match(await page.textContent("#files-message"),/Missing ; here Go to line 2/);
  assert.equal(await page.textContent("#files-status"),"Not saved");
});

// A path that the player writes stays when a folder arrives.
part("path",async (page,c) => {
  c.game.edit(door);
  await c.ready(page,c.all.get(door).text);
  await page.waitForSelector("#files-list [role=option]");
  await page.focus("#files-where");
  await page.keyboard.type("/hall/gree");
  c.game.send("Folder",{path:"/hall",entries:["door.lua","greeting.txt","notes:2"]});
  await page.waitForSelector('#files-list [data-name="notes:2"]');
  await page.keyboard.type("ting.txt");
  assert.equal(await page.inputValue("#files-where"),"/hall/greeting.txt");
  await page.keyboard.press("Enter");
  await c.ready(page,c.all.get(hello).text);
  // After Enter the field shows where it led.
  await page.fill("#files-where","/hall/rooms/../rooms");
  await page.press("#files-where","Enter");
  await page.waitForFunction(() => document.getElementById("files-where").value === "/hall/rooms");
  await page.fill("#files-where","/hall");
  await page.press("#files-where","Enter");
  await page.waitForFunction(() => document.getElementById("files-where").value === "/hall");
  // A name that ends like a line, if the list has it.
  c.game.send("Folder",{path:"/hall",entries:["notes:2"]});
  await page.waitForSelector('#files-list [data-name="notes:2"]');
  for (const [name,path,line] of [["notes:2","/hall/notes:2",undefined],["rules.txt:2","/hall/rules.txt",2]]) {
    await page.fill("#files-where",name);
    await page.press("#files-where","Enter");
    await c.kit.until(() => c.log.some(([message,body]) => message === "Client.Edit.Get" && body.path === path && body.line === line),path);
  }
});

// Two files open again at a new connection, one after the other. No tab comes twice, not even for a moment.
part("twice",async (page,c) => {
  c.game.edit(door);
  await c.ready(page,c.all.get(door).text);
  c.game.edit(hello);
  await c.kit.until(async () => (await tabs(page)).length === 2,"two");
  await page.evaluate(() => {
    window.seen = 0;
    new MutationObserver(() => { seen = Math.max(seen,document.querySelectorAll("#files-tabs [role=tab]").length); })
      .observe(document.getElementById("files-tabs"),{childList:true});
  });
  const before = c.supports();
  c.kit.socket.destroy();
  await page.waitForFunction(() => /onnection ended/.test(document.getElementById("files-status").textContent));
  await page.waitForSelector("#reconnect:enabled",{state:"attached"});
  await page.evaluate(() => document.getElementById("reconnect").click());
  await c.kit.until(() => c.supports() > before,"again");
  await page.route("**/notepad",async route => { await new Promise(r => setTimeout(r,150)); await route.continue(); });
  c.game.edit(door);
  await page.waitForTimeout(80);
  c.game.edit(hello);
  await page.waitForTimeout(80);
  c.game.edit(door);
  await page.waitForTimeout(800);
  assert.equal((await tabs(page)).length,2);
  assert.equal(await page.evaluate(() => seen),2);
});

// A script that answers later, to two saves at once, and two pages with the same text.
part("script",async (page,c) => {
  const say = line => c.game.say(line);
  say("later");
  await c.ready(page,"one");
  await page.fill(text,"two");
  await page.click("#files-save");
  await status(page,"Sending");
  await page.fill(text,"three");
  await page.click("#files-save");
  await status(page,"Sending");
  say("good");
  await c.kit.until(async () => (await tabs(page)).join() === "async","saved");
  say("bad");
  await status(page,"line 2 wrong");
  assert.deepEqual(await tabs(page),["async ●"],"the second is not saved");
  c.answers = [true];
  await page.click("#files-tabs .shut");
  assert.match(c.dialogs.pop(),/not saved/);
  // Two pages.
  say("plain one");
  await c.ready(page,"one");
  const other = await c.visit();
  await other.click("#tools-menu summary");
  await other.click("#files-open");
  await c.ready(other,"one");
  await page.fill(text,"from this page");
  await other.fill(text,"from the other");
  await other.click("#files-save");
  await status(other,"Saved");
  await status(page,"saved from another window");
  await page.click("#files-save");
  await c.kit.until(() => c.dialogs.length === 1,"asked");
  assert.match(c.dialogs[0],/newer one/);
  assert.equal(await other.inputValue(text),"from the other");
  c.answers = [true];
  await page.click("#files-save");
  await status(page,"Saved");
  await c.ready(other,"from this page");
  // The page that saved can save again without a question.
  c.dialogs.length = 0;
  await page.fill(text,"again");
  await page.click("#files-save");
  await c.ready(other,"again");
  await other.close();
  // The script opens other words while there are changes, and then the same words.
  await page.fill(text,"mine");
  say("plain new");
  await status(page,"Your changes are kept");
  await page.click("#files-save");
  await c.kit.until(() => c.dialogs.length === 1,"asked again");
  c.answers = [true];
  await page.click("#files-save");
  await status(page,"Saved");
  c.dialogs.length = 0;
  await page.fill(text,"mine too");
  say("plain mine");
  await status(page,"Your changes are kept");
  await page.click("#files-save");
  await status(page,"Saved");
  assert.deepEqual(c.dialogs,[]);
  // A script that puts its own words in place of the saved ones.
  say("upper");
  await c.kit.until(async () => (await tabs(page)).includes("upper"),"opened");
  await page.click('#files-tabs [title="upper"]');
  await c.ready(page,"a");
  await page.fill(text,"b");
  await page.click("#files-save");
  await c.ready(page,"B");
  await c.kit.until(async () => (await tabs(page)).includes("upper"),"saved");
},`tempRegexTrigger("^later$", function() mistOpenText("async", "one", function() return false, "Sending" end) end)
tempRegexTrigger("^good$", function() mistTextSaved("async", true) end)
tempRegexTrigger("^bad$", function() mistTextSaved("async", false, "line 2 wrong") end)
tempRegexTrigger("^plain (.*)$", function() mistOpenText("plain", matches[2], function() end) end)
function store(text) mistOpenText("upper", text:upper(), store) end
tempRegexTrigger("^upper$", function() mistOpenText("upper", "a", store) end)`);

// Scripts that start again open other words under the same title.
part("restart",async (page,c) => {
  c.game.say("first");
  await c.ready(page,"one");
  await page.fill(text,"mine");
  c.game.say("reset");
  await page.waitForSelector("#files",{state:"hidden"});
  await page.waitForSelector("#line:enabled");
  c.game.say("second");
  await page.evaluate(() => { if (document.getElementById("files").hidden) document.getElementById("files-open").click(); });
  await c.ready(page,"mine");
  await page.waitForTimeout(300);
  assert.deepEqual(await tabs(page),["same ●"]);
  await page.click("#files-save");
  await c.kit.until(() => c.dialogs.length === 1,"asked");
  assert.match(c.dialogs[0],/newer one/);
  assert.ok(!c.kit.received.includes("stored"));
  c.answers = [true];
  await page.click("#files-save");
  await c.kit.until(() => c.kit.received.includes("stored mine"),"saved");
  // The same words again are no newer text.
  c.dialogs.length = 0;
  await page.fill(text,"two more");
  c.game.say("reset");
  await page.waitForSelector("#files",{state:"hidden"});
  await page.waitForSelector("#line:enabled");
  c.game.say("third");
  await page.evaluate(() => { if (document.getElementById("files").hidden) document.getElementById("files-open").click(); });
  await c.ready(page,"two more");
  await page.waitForTimeout(300);
  await page.click("#files-save");
  await c.kit.until(() => c.kit.received.includes("stored two more"),"saved again");
  assert.deepEqual(c.dialogs,[]);
},`local function open(words) mistOpenText("same", words, function(text) send("stored " .. text) end) end
tempRegexTrigger("^first$", function() open("one") end)
tempRegexTrigger("^second$", function() open("another") end)
tempRegexTrigger("^third$", function() open("mine") end)
tempRegexTrigger("^reset$", function() resetProfile() end)`);

// The same at once, while the scripts start: the page sees no moment without the text.
part("startup",async (page,c) => {
  await page.evaluate(() => { if (document.getElementById("files").hidden) document.getElementById("files-open").click(); });
  await c.ready(page,"text 1");
  await page.fill(text,"mine");
  c.game.say("reset");
  await page.waitForTimeout(1500);
  await page.waitForSelector("#line:enabled");
  await page.evaluate(() => { if (document.getElementById("files").hidden) document.getElementById("files-open").click(); });
  await c.ready(page,"mine");
  await page.click("#files-save");
  await c.kit.until(() => c.dialogs.length === 1,"asked");
  assert.match(c.dialogs[0],/newer one/);
  assert.ok(!c.kit.received.includes("stored"));
},`local path, count = getMudletHomeDir() .. "/count", 1
local file = io.open(path,"r")
if file then count = tonumber(file:read("*a")) + 1 file:close() end
file = io.open(path,"w") file:write(tostring(count)) file:close()
mistOpenText("same.txt", "text " .. count, function(text) send("stored " .. text) end)
tempRegexTrigger("^reset$", function() resetProfile() end)`);

// Whatever the buttons of the game are called, those of M*st stay in the window.
for (const [width,labels] of [[360,["Load","Check syntax"]],[390,["Load in game","Check syntax"]],[1200,Array(4).fill("Reload in the whole game now!!")]])
  part("buttons"+width,async (page,c) => {
    c.game.send("Open",{id:"b",title:"/a/one.c",text:"x",version:"1",actions:labels.map((label,i) => ({name:"a"+i,label}))});
    await page.waitForFunction(count => document.querySelectorAll("#files-actions button").length === count,labels.length);
    assert.deepEqual(await page.evaluate(() => ["files-save","files-find-open","files-close","files-folders"].filter(id => {
      const button = document.getElementById(id), at = button.getBoundingClientRect();
      return button.checkVisibility() && !button.contains(document.elementFromPoint(at.x+at.width/2,at.y+at.height/2));
    })),[],"out of reach");
    // The last one can be reached with the keyboard.
    await page.focus("#files-actions button:last-child");
    assert.ok(await page.evaluate(() => {
      const button = document.activeElement, at = button.getBoundingClientRect();
      return button.contains(document.elementFromPoint(at.right-8,at.y+at.height/2));
    }));
  },"",{width,height:700});

// In a browser the address has no key any more, so a reload shows a page without the game.
part("key",async (page,c) => {
  c.game.edit(door);
  await c.ready(page,c.all.get(door).text);
  await page.fill(text,"mine");
  await page.waitForTimeout(100);
  await page.reload();
  await page.waitForTimeout(500);
  await page.goto("about:blank");
  await page.goto(c.kit.url);
  await page.waitForSelector("#line:enabled");
  await page.evaluate(() => document.getElementById("files-open").click());
  await c.ready(page,"mine");
  // A new try before the page has heard of the game.
  await page.route("**/state",route => route.abort());
  await page.reload();
  await page.goto("about:blank");
  await page.goto(c.kit.url);
  await page.waitForTimeout(300);
  await page.unroute("**/state");
  await page.goto("about:blank");
  await page.goto(c.kit.url);
  await page.waitForSelector("#line:enabled");
  await page.evaluate(() => document.getElementById("files-open").click());
  await c.ready(page,"mine");
});

// Closed in one window, with changes in the other.
part("left",async (page,c) => {
  c.game.edit(door);
  await c.ready(page,c.all.get(door).text);
  const other = await c.visit();
  await other.evaluate(() => document.getElementById("files-open").click());
  await c.ready(other,c.all.get(door).text);
  await page.fill(text,"mine");
  await other.click("#files-tabs .shut");
  await status(page,"closed in another window");
  await page.click("#files-save");
  await status(page,"Open it again in the game");
  assert.equal(c.saves().length,0);
  c.game.edit(door);
  await c.kit.until(async () => (await tabs(page)).length === 1,"taken up");
  await status(page,"Your changes are kept");
  c.answers = [true];
  await page.click("#files-save");
  await c.kit.until(() => c.all.get(door).text === "mine","saved");
});

// More texts than there is room for, and what the player asked for is one of them.
part("refused",async (page,c) => {
  for (let i = 0; i < 20; i++) c.game.send("Open",{id:"n"+i,title:`/x/${i}.txt`,text:"x",version:"1"});
  await c.kit.until(async () => (await tabs(page)).length === 20,"all open");
  await page.fill("#files-where",hello);
  await page.press("#files-where","Enter");
  await page.waitForFunction(() => /greeting.txt did not open: too many texts are open/.test(document.getElementById("files-trouble").textContent));
});

// A folder that arrives late says nothing about a file that did not open.
part("late",async (page,c) => {
  const trouble = () => page.textContent("#files-trouble");
  await page.evaluate(() => document.getElementById("files-open").click());
  await c.kit.until(async () => (await page.inputValue("#files-where")) === "/hall","the folder");
  // The game keeps its answers to itself for now.
  const write = c.kit.socket.write;
  c.kit.socket.write = () => true;
  await page.click("#files-refresh");
  await c.kit.until(() => c.log.filter(([name]) => name === "Client.Edit.Get").length === 2,"asked again");
  await page.fill("#files-where","/hall/none.lua");
  await page.press("#files-where","Enter");
  await c.kit.until(() => c.log.filter(([name]) => name === "Client.Edit.Get").length === 3,"asked for a file");
  c.kit.socket.write = write;
  c.game.send("Error",{path:"/hall/none.lua",message:"Not for you."});
  await c.kit.until(async () => (await trouble()).includes("Not for you"),"said");
  c.game.send("Folder",{path:"/hall",entries:["late.txt"]});
  await page.waitForFunction(() => document.getElementById("files-list").textContent.includes("late.txt"));
  assert.match(await trouble(),/Not for you/);
});

// The first folder comes while the player is already in the field for a path. The next key must not land behind it.
part("typed early",async (page,c) => {
  let arrive;
  const held = new Promise(done => arrive = done);
  await page.route("**/notepad",async route => {
    if (route.request().postData()?.includes('"folder"')) await held;
    await route.continue();
  });
  await page.evaluate(() => document.getElementById("files-open").click());
  await page.focus("#files-where");
  assert.equal(await page.inputValue("#files-where"),"");
  arrive();
  await page.waitForFunction(() => document.getElementById("files-where").value === "/hall");
  await page.keyboard.type(hello);
  await page.keyboard.press("Enter");
  await c.ready(page,c.all.get(hello).text);
  assert.equal(c.log.filter(([name]) => name === "Client.Edit.Get").at(-1)[1].path,hello);
});

// The same folder once more leaves the cursor where the player put it.
part("same folder",async (page,c) => {
  await page.evaluate(() => document.getElementById("files-open").click());
  await page.waitForFunction(() => document.getElementById("files-where").value === "/hall");
  await page.focus("#files-where");
  await page.keyboard.press("End");
  c.game.send("Folder",{path:"/hall",entries:["new.txt"]});
  await page.waitForFunction(() => document.getElementById("files-list").textContent.includes("new.txt"));
  await page.keyboard.type("/x");
  assert.equal(await page.inputValue("#files-where"),"/hall/x");
});

// The player asks for a file, and the game for a password.
part("password",async (page,c) => {
  c.game.edit(door);
  await c.ready(page,c.all.get(door).text);
  await page.fill("#files-where",hello);
  await page.press("#files-where","Enter");
  await c.kit.until(() => c.log.some(([name]) => name === "Client.Edit.Get"),"asked for");
  await c.ready(page,c.all.get(hello).text);
  await page.waitForFunction(() => document.activeElement.id === "files-text");
  c.kit.socket.write(Buffer.from([255,251,1]));
  c.game.say("Password:");
  await page.waitForFunction(() => document.activeElement.id === "line");
  c.kit.socket.write(Buffer.from([255,252,1]));
  await page.waitForFunction(() => document.getElementById("line").type === "text");
  // Somebody who writes there is not disturbed.
  await page.click(text);
  await page.keyboard.type("x");
  c.kit.socket.write(Buffer.from([255,251,1]));
  await page.waitForFunction(() => document.getElementById("line").type === "password");
  await page.waitForTimeout(200);
  assert.equal(await active(page),"files-text");
});

// A script opens a text while the game already waits for a password.
part("hidden",async (page,c) => {
  await page.focus("#line");
  c.kit.socket.write(Buffer.from([255,251,1]));
  c.game.say("Password:");
  await page.waitForFunction(() => document.getElementById("line").type === "password");
  c.game.say("OPENIT");
  await c.ready(page,"words");
  await page.waitForTimeout(200);
  await page.keyboard.type("hunter2");
  assert.deepEqual([await page.inputValue(text),await page.inputValue("#line")],["words","hunter2"]);
},`tempRegexTrigger("^OPENIT$",function() mistOpenText("scr","words",function() end) end)`);

// The game answers a save with a text of its own, which the page cannot read at once, or at all.
for (const mode of ["slow","lost"]) part("replaced "+mode,async (page,c) => {
  const open = (words,version) => c.game.send("Open",{id:"x",title:"/a/one.txt",text:words,version});
  c.swallow();
  open("old","1");
  await c.ready(page,"old");
  await page.fill(text,"mine");
  c.answers = [true];
  await page.click("#files-save");
  await c.kit.until(() => c.saves().length === 1,"saved");
  let reads = 0;
  await page.route("**/notepad",async route => {
    if (route.request().postData()?.includes('"readText"')) {
      reads++;
      if (mode === "lost") return route.abort();
      await new Promise(done => setTimeout(done,1500));
    }
    await route.continue();
  });
  open("MINE by the game","2");
  await page.waitForTimeout(300);
  c.game.send("Saved",{id:"x",version:"2"});
  await c.kit.until(() => reads,"read");
  await page.click(text);
  await page.keyboard.press("End");
  await page.keyboard.type(" plus");
  await page.waitForTimeout(1800);
  c.dialogs.length = 0;
  await page.click("#files-save");
  await c.kit.until(() => c.dialogs.length || c.saves().length > 1,"an answer");
  assert.match(c.dialogs[0] ?? "",/has changed/);
  assert.equal(c.saves().length,1);
});

// Save in the menu of a tab is for that tab, also when the player goes on to another one.
part("menu",async (page,c) => {
  c.game.send("Open",{id:"a",title:"/one.txt",text:"1",version:"1"});
  await c.ready(page,"1");
  await page.fill(text,"half done");
  c.game.send("Open",{id:"b",title:"/two.txt",text:"2",version:"1"});
  const tab = name => page.locator("#files-tabs [role=tab]",{hasText:name});
  await tab("two.txt").waitFor();
  await page.route("**/notepad",async route => {
    if (route.request().postData()?.includes('"readText"')) await new Promise(done => setTimeout(done,1000));
    await route.continue();
  });
  await tab("two.txt").click({button:"right"});
  await page.getByRole("menuitem",{name:"Save",exact:true}).click();
  await tab("one.txt").click();
  await page.waitForTimeout(1800);
  assert.deepEqual([c.saves(),c.dialogs],[[],[]]);
});

// A name in a list can begin like a path, and an address is not a file.
part("names",async (page,c) => {
  c.game.edit(door);
  await c.ready(page,c.all.get(door).text);
  c.game.send("Folder",{path:"/hall",entries:["~old.txt"]});
  await page.locator("#files-list [role=option]",{hasText:"~old.txt"}).click();
  await c.kit.until(() => c.log.some(([name,body]) => name === "Client.Edit.Get" && body.path.endsWith("old.txt")),"asked for");
  assert.equal(c.log.findLast(([name]) => name === "Client.Edit.Get")[1].path,"/hall/~old.txt");
});
part("address",async (page,c) => {
  c.game.edit(door);
  await c.ready(page,c.all.get(door).text);
  c.game.say("See www.example.com/page.c and lib/page.c now");
  const link = page.locator(".file-link",{hasText:"lib/page.c"});
  await link.waitFor();
  assert.equal(await page.locator(".file-link",{hasText:"example"}).count(),0);
});

// Deleting everything is a change too, and it stays when the scripts start again.
part("emptied",async (page,c) => {
  c.game.say("OPENIT");
  await c.ready(page,"words");
  await page.fill(text,"");
  await page.waitForTimeout(100);
  c.game.say("RESET");
  await page.waitForFunction(() => /Files/.test(document.getElementById("notice").textContent));
  await page.evaluate(() => document.getElementById("files-open").click());
  await status(page,"The script that opened this text has ended");
},`tempRegexTrigger("^OPENIT$",function() mistOpenText("scr","words",function() end) end)
tempRegexTrigger("^RESET$",function() resetProfile() end)`);

// The game answers the save, and another change comes right behind the answer.
part("burst",async (page,c) => {
  c.swallow();
  c.game.send("Open",{id:"x",title:"/a/one.txt",text:"old",version:"1"});
  await c.ready(page,"old");
  await page.fill(text,"mine");
  c.answers = [true];
  await page.click("#files-save");
  await c.kit.until(() => c.saves().length === 1,"saved");
  await page.fill(text,"mine and more");
  await c.together(() => {
    c.game.send("Saved",{id:"x",version:"2"});
    c.game.send("Open",{id:"x",title:"/a/one.txt",text:"THEIRS",version:"3"});
  });
  await status(page,"Opened again");
  c.dialogs.length = 0;
  await page.click("#files-save");
  await c.kit.until(() => c.dialogs.length || c.saves().length > 1,"an answer");
  assert.match(c.dialogs[0] ?? "",/has changed/);
  assert.equal(c.saves().length,1);
  // Why a save failed is not lost behind such an open.
  c.answers = [true];
  await page.click("#files-save");
  await c.kit.until(() => c.saves().length === 2,"saved over it");
  await c.together(() => {
    c.game.send("Error",{id:"x",message:"Disk full."});
    c.game.send("Open",{id:"x",title:"/a/one.txt",text:"THEIRS",version:"4"});
  });
  await status(page,"Disk full. Opened again");
});

// An id, or a title with a simple version, that the game uses again for another text.
for (const [name,second,close] of [["id",{id:"ed",title:"/b.txt"}],["title",{id:"room2",title:"/a.txt"},true]]) part("reused "+name,async (page,c) => {
  c.swallow();
  c.game.send("Open",{id:"ed",title:"/a.txt",text:"A",version:"1"});
  await c.ready(page,"A");
  await page.fill(text,"words for A");
  if (close) {
    c.game.send("Close",{id:"ed"});
    await status(page,"The game closed this text");
  }
  c.game.send("Open",{...second,text:"B",version:"1"});
  await page.waitForFunction(() => document.querySelectorAll("#files-tabs [role=tab]").length === 2);
  assert.deepEqual(await tabs(page),["a.txt ●",second.title.slice(1)]);
  assert.equal(await page.inputValue(text),"words for A");
  await page.click("#files-save");
  await status(page,"The game has closed this text");
  assert.deepEqual(c.saves(),[]);
  await page.locator("#files-tabs [role=tab]").nth(1).click();
  await c.ready(page,"B");
});

// The game closes the text that the player writes in.
part("shut",async (page,c) => {
  c.swallow();
  for (const id of ["b","a"]) {
    c.game.send("Open",{id,title:`/${id}.txt`,text:id,version:"1"});
    await page.locator("#files-tabs [role=tab]",{hasText:id+".txt"}).click();
    await c.ready(page,id);
  }
  await page.focus(text);
  await page.keyboard.type("x");
  c.answers = [true];
  await page.keyboard.press("Control+s");
  await c.kit.until(() => c.saves().length === 1,"saved");
  c.game.send("Saved",{id:"a",version:"2"});
  c.game.send("Close",{id:"a"});
  await c.ready(page,"b");
  await status(page,"The game closed “a.txt”");
  await page.keyboard.type("still typing ");
  assert.deepEqual([await page.inputValue(text),await page.inputValue("#line"),await tabs(page)],["b","",["b.txt"]]);
});

// A file from the list is slow, and the player goes on writing in the one before.
part("sentence",async (page,c) => {
  c.swallow();
  c.game.edit(hello);
  await c.ready(page,c.all.get(hello).text);
  c.game.send("Folder",{path:"/hall",entries:["late.txt"]});
  await page.locator("#files-list [role=option]",{hasText:"late.txt"}).click();
  await page.click(text);
  await page.keyboard.press("Control+End");
  await page.keyboard.type(" The first half");
  c.game.send("Open",{id:"late",title:"/hall/late.txt",text:"late",version:"1"});
  await page.locator("#files-tabs [role=tab]",{hasText:"late.txt"}).waitFor();
  await page.waitForTimeout(200);
  await page.keyboard.type(" and the second");
  assert.match(await page.inputValue(text),/The first half and the second$/);
  assert.deepEqual(await tabs(page),["greeting.txt ●","late.txt"]);
});

// The game moves the start of its files, and refuses something that nobody asked for here.
part("offer",async (page,c) => {
  c.swallow();
  await page.evaluate(() => document.getElementById("files-open").click());
  await page.waitForFunction(() => document.getElementById("files-where").value === "/hall");
  c.game.send("Folder",{path:"/hall",entries:["one.txt","two.txt"]});
  for (const name of ["one.txt","two.txt"]) await page.locator("#files-list [role=option]",{hasText:name}).click();
  c.game.send("Error",{path:"/else.txt",message:"Not that."});
  await page.waitForFunction(() => /Not that/.test(document.getElementById("files-trouble").textContent));
  // The first one is still wanted, so it comes to the front.
  c.game.send("Open",{id:"1",title:"/hall/one.txt",text:"1",version:"1"});
  await c.ready(page,"1");
  c.game.send("Offer",{folder:"/hall/rooms"});
  await page.waitForFunction(() => document.getElementById("files-where").value === "/hall/rooms");
});

// The desktop window hears of unsaved words, also if the first try is lost.
part("unheard",async (page,c) => {
  c.game.edit(hello);
  await c.ready(page,c.all.get(hello).text);
  let tries = 0;
  await page.route("**/notepad",route => route.request().postData()?.includes('"unsaved":true') && !tries++ ? route.abort() : route.continue());
  await page.fill(text,"words");
  await c.kit.until(() => tries > 1,"told again");
});

// What the game says stays to be read, also when it sends the text again with it.
part("remark",async (page,c) => {
  c.swallow();
  const file = {id:"x",title:"/a/one.txt",actions:[{name:"fmt",label:"Format"}]}, remark = "Saved, but line 3 has a mistake.";
  c.game.send("Open",{...file,text:"old",version:"1"});
  await c.ready(page,"old");
  await page.fill(text,"mine");
  c.answers = [true];
  await page.click("#files-save");
  await c.kit.until(() => c.saves().length === 1,"saved");
  c.together(() => {
    c.game.send("Open",{...file,text:"mine, clean",version:"2"});
    c.game.send("Saved",{id:"x",version:"2",message:remark});
  });
  await c.ready(page,"mine, clean");
  await page.waitForTimeout(300);
  assert.match(await page.textContent("#files-status"),/line 3 has a mistake/);
  await page.click("#files-actions button");
  c.together(() => {
    c.game.send("Open",{...file,text:"formatted",version:"3"});
    c.game.send("Done",{id:"x",message:"Line 1: missing end",line:1});
  });
  await c.ready(page,"formatted");
  await page.waitForTimeout(300);
  assert.match(await page.textContent("#files-message"),/missing end.*Go to line 1/);
});

// A script opens its text again, and calls the save from before that a good one.
part("renewed",async (page,c) => {
  c.game.say("renew start");
  await c.ready(page,"start");
  await page.fill(text,"mine");
  await page.click("#files-save");
  await status(page,"Your changes are kept");
  c.game.say("yes");
  await c.ready(page,"by the script");
  await page.fill(text,"my words");
  c.game.say("renew newer");
  await status(page,"Your changes are kept");
  c.game.say("yes");
  await page.waitForTimeout(400);
  await page.click("#files-save");
  await c.kit.until(() => c.dialogs.length === 1,"asked");
  assert.match(c.dialogs[0],/newer one/);
},`function store() mistOpenText("t.txt", "by the script", store) return false, "Sending" end
tempRegexTrigger("^renew (.*)$", function() mistOpenText("t.txt", matches[2], store) end)
tempRegexTrigger("^yes$", function() mistTextSaved("t.txt", true) end)`);

// The same, but the page hears of the text that was opened again before the answer to its save.
part("renewed first",async (page,c) => {
  let arrive, answered = false;
  const held = new Promise(done => arrive = done);
  await page.route("**/notepad",async route => {
    const response = await route.fetch();
    if (route.request().postData()?.includes('"saveText"')) {
      await held;
      answered = true;
    }
    await route.fulfill({response});
  });
  c.game.say("renew start");
  await c.ready(page,"start");
  await page.fill(text,"mine");
  await page.click("#files-save");
  await status(page,"Your changes are kept");
  arrive();
  await c.kit.until(() => answered,"answered");
  await page.waitForTimeout(300);
  await status(page,"Your changes are kept");
  assert.equal(await page.inputValue(text),"mine");
},`function store() mistOpenText("t.txt", "by the script", store) return false, "Sending" end
tempRegexTrigger("^renew (.*)$", function() mistOpenText("t.txt", matches[2], store) end)`);

// A reload while the second save is on its way. Only the first has been answered.
part("second",async (page,c) => {
  c.swallow();
  c.game.send("Open",{id:"x",title:"/a/one.txt",text:"v1",version:"1"});
  await c.ready(page,"v1");
  c.answers = [true];
  await page.fill(text,"mine");
  await page.click("#files-save");
  await c.kit.until(() => c.saves().length === 1,"saved");
  c.game.send("Saved",{id:"x",version:"2"});
  await status(page,"Saved");
  await page.fill(text,"mine again");
  await page.click("#files-save");
  await c.kit.until(() => c.saves().length === 2,"saved again");
  await page.goto("about:blank");
  c.game.send("Open",{id:"x",title:"/a/one.txt",text:"of somebody else",version:"3"});
  await page.waitForTimeout(300);
  await page.goto(c.kit.url.replace("/#","/?a#"));
  await page.waitForSelector("#line:enabled");
  await page.evaluate(() => { if (document.getElementById("files").hidden) document.getElementById("files-open").click(); });
  await c.ready(page,"mine again");
  c.game.send("Error",{id:"x",message:"Disk full"});
  await status(page,"Disk full");
  c.dialogs.length = 0;
  await page.click("#files-save");
  await c.kit.until(() => c.dialogs.length === 1,"asked");
  assert.match(c.dialogs[0],/newer one/);
  assert.equal(c.saves().length,2);
});

// Delete goes on working from tab to tab, and never in a text. One very long line goes without colors.
part("delete",async (page,c) => {
  c.swallow();
  for (const name of ["a","b","c"]) {
    c.game.send("Open",{id:name,title:`/x/${name}.c`,text:name === "b" ? `"${"b".repeat(11000)}"` : `"${name}"`,version:"1"});
    await c.kit.until(async () => (await tabs(page)).includes(name+".c"),"opened");
    await page.click("#files-tabs [role=tab]:last-child");
  }
  await c.ready(page,'"c"');
  assert.ok(await page.evaluate(() => !!document.querySelector("#files .painted")));
  await page.focus("#files-tabs [aria-selected=true]");
  await page.keyboard.press("Delete");
  await page.waitForFunction(() => document.getElementById("files-text").value.length > 11000);
  assert.ok(await page.evaluate(() => !document.querySelector("#files .painted")));
  await page.waitForTimeout(200);
  await page.keyboard.press("Delete");
  await c.ready(page,'"a"');
  assert.deepEqual(await tabs(page),["a.c"]);
  // Read only from now on, with words in it.
  await page.fill(text,"mine");
  c.game.send("Open",{id:"a",title:"/x/a.c",text:"new",version:"2",readonly:true});
  await page.waitForFunction(() => document.getElementById("files-text").readOnly);
  await page.focus(text);
  await page.keyboard.press("Control+s");
  await status(page,"read only now");
});

// The Linux desktop window: each field has its own history.
part("undo",async (first,c) => {
  await first.close();
  const page = await c.visit({desktop:true}), at = () => page.inputValue(text), press = async (...keys) => { for (const key of keys) await page.keyboard.press(key); };
  c.swallow();
  c.game.send("Open",{id:"x",title:"/a/one.txt",text:"old\nend",version:"1"});
  await c.ready(page,"old\nend");
  await page.focus(text);
  await press("Control+Home");
  await page.keyboard.type("one two");
  await page.focus("#line");
  await page.keyboard.type("look");
  await page.focus(text);
  await press("Control+z");
  assert.equal(await at(),"one old\nend");
  assert.equal(await page.inputValue("#line"),"look");
  await press("Control+z","Control+z");
  assert.equal(await at(),"old\nend");
  await press("Control+y","Control+Shift+z");
  assert.equal(await at(),"one twoold\nend");
  await press("Control+z");
  await page.keyboard.type("X");
  await press("Control+y");
  assert.equal(await at(),"one Xold\nend","nothing to do again");
  await press("Control+a","Delete","Control+z");
  assert.equal(await at(),"one Xold\nend");
  await press("Control+End","Backspace","Backspace","Control+z");
  assert.equal(await at(),"one Xold\nend");
  // On a keyboard with other letters.
  await page.evaluate(() => document.activeElement.dispatchEvent(new KeyboardEvent("keydown",{key:"я",code:"KeyZ",ctrlKey:true,bubbles:true,cancelable:true})));
  assert.equal(await at(),"one old\nend");
  await page.focus("#line");
  await press("Control+z");
  assert.equal(await page.inputValue("#line"),"");
  // Another text in the same field does not get the words of this one.
  c.game.send("Open",{id:"y",title:"/a/two.txt",text:"two",version:"1"});
  await c.kit.until(async () => (await tabs(page)).length === 2,"opened");
  await page.click("#files-tabs [role=tab]:last-child");
  await c.ready(page,"two");
  await page.focus(text);
  await press("Control+z");
  assert.equal(await at(),"two");
});

// More browsers at once only wait for each other.
await Promise.all(Array.from({length:8},async () => { while (waiting.length) await waiting.shift()(); }));
assert.deepEqual(failed,[]);
console.log("Files answers: PASS");
