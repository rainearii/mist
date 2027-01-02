// Script windows and map views in windows of their own.
// Build the Rust binary first. Set CHROMIUM to a local executable.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

async function until(predicate, what = "the client", limit = 8000) {
  for (const end = performance.now() + limit; performance.now() < end;) {
    if (await predicate()) return;
    await pause(50);
  }
  throw Error("Timed out waiting for " + what);
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-console-"));
const server = net.createServer();
let child;
try {
  const script = path.join(home, "own.lua");
  fs.writeFileSync(script,`
    registerAnonymousEventHandler("sysUserWindowResizeEvent",function(_,w,h,name)
      send("resized "..name.." "..w.."x"..h,false)
    end)
    local deck=Geyser.UserWindow:new{name="deck",titleText="Captain",x=20,y=30,width=300,height=220}
    local cargo=Geyser.Label:new({name="cargo",x="50%",y=0,width="50%",height=30},deck)
    cargo:echo("Cargo")
    cargo:setClickCallback(function() send("cargo",false) end)
    local hull=Geyser.Gauge:new({name="hull",x=0,y=0,width="50%",height=20},deck)
    hull:setValue(50,100)
    enableCommandLine("deck")
    setCmdLineAction("deck",function(s) send("chat "..s,false) end)
    openUserWindow("log")
    setWindowWrap("log",200)
    enableScrolling("log")
    for i=1,80 do echo("log","Entry "..i.."\\n") end
    echoLink("log","Harbour",[[send("harbour",false)]],"Go there",true)
    echoPopup("log"," Menu",{[[send("one",false)]],[[send("two",false)]]},{"First","Second"},true)
    tempExactMatchTrigger("Back",function() scrollTo("log",5) end)
    tempExactMatchTrigger("More",function() echo("log","\\nEntry more\\n") end)
    tempExactMatchTrigger("Hull",function() hull:setValue(75,100) end)
    tempExactMatchTrigger("Retitle",function() setUserWindowTitle("deck","Bridge") end)
    tempExactMatchTrigger("Small",function() deck:resize(200,100) end)
    tempExactMatchTrigger("Hide",function() hideWindow("deck") end)
    tempExactMatchTrigger("Show",function() showWindow("deck") end)
    tempExactMatchTrigger("Many",function() for i=1,9 do openUserWindow("w"..i) end end)
    tempExactMatchTrigger("Few",function() for i=1,9 do hideWindow("w"..i) end end)
    tempExactMatchTrigger("Reset",function() resetProfile() end)
    tempKey(mudlet.key.F6,function() send("f6",false) end)
    local area=getAreaTable().Coast or addAreaName("Coast")
    addRoom(1,area); setRoomName(1,"Pier"); setRoomCoordinates(1,0,0,0); centerview(1)
    addRoom(2,area); setRoomName(2,"Lookout"); setRoomCoordinates(2,2,1,0); setExit(1,2,"n")
    local id=assert(createMapView(area))
    tempExactMatchTrigger("Close view",function() closeMapView(id) end)
  `);
  let socket, diagnostics="", received="";
  server.on("connection", peer => {
    socket = peer;
    peer.on("error",()=>{});
    peer.on("data", bytes => received += bytes.toString("latin1"));
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const start = async () => {
    diagnostics = ""; socket = undefined;
    child = spawn(binary, ["127.0.0.1",String(server.address().port),"--web","--home",home,"--script",script],
      {stdio:["ignore","ignore","pipe"]});
    child.stderr.on("data", bytes => diagnostics += bytes.toString());
    await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
    return diagnostics.match(/Console: (\S+)/)[1];
  };
  const say = line => socket.write(line+"\r\n");
  const got = text => until(() => received.includes(text), text);
  const errors=[];
  const open = async (url, init) => {
    const context = await browser.newContext({viewport:{width:1180,height:760}});
    await context.grantPermissions(["clipboard-read","clipboard-write"]).catch(()=>{});
    if (init) await context.addInitScript(init);
    const page = await context.newPage();
    page.on("pageerror", error => errors.push(error));
    page.setDefaultTimeout(6000);
    await page.goto(url);
    return page;
  };
  const saved = () => {
    const file = fs.readdirSync(home,{recursive:true}).find(name => String(name).endsWith("own-windows.json"));
    return file ? JSON.parse(fs.readFileSync(path.join(home,String(file)),"utf8")) : {windows:{},views:{}};
  };
  const popupFrom = async (page, act) => {
    const [popup] = await Promise.all([page.waitForEvent("popup"), act()]);
    popup.setDefaultTimeout(6000);
    popup.on("pageerror", error => errors.push(error));
    return popup;
  };

  let url = await start();
  let page = await open(url);
  const token = url.split("#")[1];
  const deck = page.locator("#panels .userwindow[data-name=deck]");
  const log = page.locator("#panels .userwindow[data-name=log]");
  await deck.waitFor();
  await log.waitFor();
  assert.equal(page.context().pages().length,1,"a script opens no desktop window");
  const before = {box:await deck.boundingBox(), order:await page.locator("#panels > .userwindow").evaluateAll(l=>l.map(n=>n.dataset.name))};

  if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"page.png")});
  // Out, by its header.
  const child1 = await popupFrom(page, () => deck.locator("select").selectOption("own"));
  const own = child1.locator("#panels .userwindow[data-name=deck]");
  await own.waitFor();
  await deck.waitFor({state:"detached"});
  assert.equal(await child1.title(),"Captain");
  assert.equal(child1.url(),"about:blank");
  assert.ok(!(await child1.evaluate(() => document.documentElement.outerHTML)).includes(token),"no token in the child");
  await until(() => child1.evaluate(() => getComputedStyle(document.querySelector(".panel-bar")).display === "flex"), "its styles");
  const fills = () => child1.evaluate(() => {
    const box = document.querySelector(".userwindow").getBoundingClientRect();
    return box.x === 0 && box.y === 0 && box.width === innerWidth && box.height === innerHeight;
  });
  await until(fills, "the window to fill");
  assert.equal(await own.locator("option[value=own]").textContent(),"Bring back");
  assert.equal(await own.locator("select").inputValue(),"apart");
  assert.ok(await own.locator("option[value=left]").isDisabled());
  assert.equal((await own.locator(".panel-scale").isVisible()),false);
  await until(() => saved().windows.deck, "own-windows.json");

  if (process.env.SHOTS) await child1.screenshot({path:path.join(process.env.SHOTS,"deck.png")});

  // Clicks, the command line, output and gauges.
  await own.locator("[data-name=cargo]").click();
  await got("cargo\r\n");
  await own.locator(".commandline input").fill("ahoy");
  await own.locator(".commandline input").press("Enter");
  await got("chat ahoy");
  const gauge = () => own.locator("[data-name^=hull]").evaluateAll(l=>l.map(n=>n.getBoundingClientRect().width).join());
  const half = await gauge();
  say("Hull");
  await until(async () => await gauge() !== half, "the gauge");
  say("Retitle");
  await until(async () => await child1.title() === "Bridge", "the title");

  // A resize reaches the script and moves the percentage label.
  received = "";
  await child1.setViewportSize({width:520,height:330});
  await got("resized deck 520x300");
  await until(async () => (await own.locator("[data-name=cargo]").boundingBox()).width === 260, "the label");
  // The player's window wins over the script's size.
  received = "";
  say("Small");
  await got("resized deck 520x300");
  assert.ok(await fills());

  // Keys: a script's key works, and typing goes to the game's command line.
  await own.locator(".panel-bar strong").click();
  await child1.keyboard.press("F6");
  await got("f6");
  await child1.keyboard.press("k");
  await until(async () => await page.locator("#line").inputValue() === "k", "typing");
  await page.locator("#line").fill("north");
  await own.locator(".panel-bar strong").click();
  await child1.keyboard.press("Backspace");
  await until(async () => await page.locator("#line").inputValue() === "nort", "Backspace");
  await page.locator("#line").fill("");

  // A password prompt closes the child's command line and hides its text there.
  await own.locator(".commandline input").fill("half typed");
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#line[type=password]");
  await until(() => own.locator(".commandline input").isDisabled(), "the closed command line");
  assert.equal(await own.locator(".commandline input").inputValue(),"");
  received = "";
  // Enter sends nothing, even if the field were open.
  await own.locator(".commandline input").evaluate(input => {
    input.disabled = false;
    input.value = "half open";
    input.focus();
  });
  await child1.keyboard.press("Enter");
  await own.locator(".commandline input").evaluate(input => { input.disabled = true; input.value = ""; });
  await own.locator("[data-name=cargo]").click({force:true}).catch(()=>{});
  await own.locator(".panel-bar strong").click();
  await child1.keyboard.press("F6");
  await child1.keyboard.press("q");
  await pause(400);
  assert.doesNotMatch(received,/cargo|f6|half/);
  await page.locator("#line").fill("");
  socket.write(Buffer.from([255,252,1]));
  await page.waitForSelector("#line[type=text]");
  await until(() => own.locator(".commandline input").isEnabled(), "the open command line");

  // The console: scroll place, links, a popup menu, selection and find.
  const output = log.locator(".miniconsole");
  await output.evaluate(node => { node.scrollTop = 300; });
  await pause(100);
  const list = page.locator("#panel-choices");
  const viaMenu = key => page.locator('[data-own="'+key+'"]').evaluate(button => button.click());
  const child2 = await popupFrom(page, () => viaMenu("w:log"));
  const ownLog = child2.locator("[data-name=log].userwindow"), ownOutput = ownLog.locator(".miniconsole");
  await ownLog.waitFor();
  const top = () => ownOutput.evaluate(node => node.scrollTop);
  await until(async () => Math.abs(await top()-300) < 2, "the scroll place");
  // The console drops old lines as text arrives, so measure a line, not the offset.
  const place = () => ownLog.getByText("Entry 50",{exact:true}).evaluate(node => node.getBoundingClientRect().top);
  const reading = await place();
  say("More");
  await ownLog.getByText("Entry more").waitFor();
  assert.ok(Math.abs(await place()-reading) < 2,"new output leaves a reader in place");
  await ownLog.getByText("Harbour").click();
  await got("harbour");
  await ownLog.getByRole("button",{name:"Menu"}).click();
  await child2.locator("#link-menu button").nth(1).click();
  await got("two");
  // Middle click works here too, also after a script went back to rows that lack the newest.
  const atEnd = () => ownOutput.evaluate(node => node.textContent.includes("Entry more") &&
    node.scrollHeight-node.scrollTop-node.clientHeight <= 3);
  await ownOutput.evaluate(node => { node.scrollTop = 100; });
  assert.ok(!await atEnd());
  await ownOutput.click({button:"middle",position:{x:200,y:20}});
  await until(atEnd, "the end after a middle click");
  say("Back");
  await until(async () => !(await ownOutput.textContent()).includes("Entry more"), "the older rows");
  await ownOutput.click({button:"middle",position:{x:200,y:20}});
  await until(atEnd, "the newest rows");
  const select = () => child2.evaluate(() => {
    const row = [...document.querySelectorAll(".miniconsole > div")].find(n => n.textContent.trim() === "Entry 40");
    row.scrollIntoView({block:"center"});
    getSelection().selectAllChildren(row);
  });
  await select();
  await ownLog.getByText("Entry 40",{exact:true}).click({button:"right"});
  await child2.locator("#link-menu").getByRole("menuitem",{name:"Copy",exact:true}).click();
  await until(async () => (await child2.evaluate(() => navigator.clipboard.readText()).catch(()=>"")).includes("Entry 40"), "the copy");
  // While a password is asked for, the same click only copies.
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#line[type=password]");
  await select();
  await ownLog.getByText("Entry 40",{exact:true}).click({button:"right"});
  const offered=await child2.locator("#link-menu button").allTextContents();
  assert.equal(offered[0],"Copy");
  assert.ok(offered.every(item=>item.startsWith("Copy")),offered.join());
  await child2.keyboard.press("Escape");
  socket.write(Buffer.from([255,252,1]));
  await page.waitForSelector("#line[type=text]");
  await ownOutput.click();
  await child2.keyboard.press("Control+f");
  await child2.locator("dialog[open]").waitFor();
  assert.equal(await page.locator("dialog[open]").count(),0);
  await child2.keyboard.press("Escape");
  await child2.locator("dialog[open]").waitFor({state:"detached"});
  await ownOutput.evaluate(node => { node.scrollTop = 200; });
  await pause(150);

  // Back again: by the header, and by closing the window.
  await ownLog.locator("select").selectOption("own");
  await until(() => child2.isClosed(), "the closed window");
  await log.waitFor();
  await until(async () => Math.abs(await output.evaluate(node => node.scrollTop)-200) < 2, "the scroll place in the page");
  await until(() => !saved().windows.log, "log to be forgotten");
  await child1.close();
  await deck.waitFor();
  await until(async () => JSON.stringify(await deck.boundingBox()) === JSON.stringify(before.box), "the old place");
  assert.deepEqual(await page.locator("#panels > .userwindow").evaluateAll(l=>l.map(n=>n.dataset.name)),before.order);
  assert.equal(await deck.locator("option[value=own]").textContent(),"Move to its own window");
  await until(() => !saved().windows.deck, "deck to be forgotten");

  // A map view.
  const view = page.locator(".map-view[data-view]");
  await view.waitFor();
  const viewBox = await view.boundingBox();
  const child3 = await popupFrom(page, () => view.locator(".view-own").click());
  const ownView = child3.locator(".map-view[data-view]");
  await ownView.waitFor();
  await child3.setViewportSize({width:640,height:480});
  await until(() => ownView.locator(".view-stage canvas").first().evaluate(c =>
    c.clientWidth === innerWidth && c.width >= innerWidth && c.clientHeight > 300), "the map to fit");
  assert.ok(await ownView.locator(".view-dock").isHidden());
  if (process.env.SHOTS) await child3.screenshot({path:path.join(process.env.SHOTS,"view.png")});
  const zoom = await ownView.locator("[data-camera=reset]").textContent();
  await ownView.locator("[data-camera=in]").click();
  await until(async () => await ownView.locator("[data-camera=reset]").textContent() !== zoom, "the zoom");
  await ownView.locator(".view-solid").click();
  const solid = ownView.locator("canvas.map3d");
  if (await solid.waitFor({timeout:4000}).then(()=>true,()=>false)) {
    const painted = where => until(() => where.locator("canvas.map3d").evaluate(c => new Promise(done => {
      const probe = document.createElement("canvas"); probe.width = probe.height = 40;
      c.ownerDocument.defaultView.requestAnimationFrame(() => {
        probe.getContext("2d").drawImage(c,0,0,40,40);
        done(c.width > 300);
      });
    })), "the 3D map");
    await painted(ownView);
    console.log("3D view checked");
  } else console.log("3D view unavailable here");
  await ownView.locator(".view-own").click();
  await view.waitFor();
  assert.deepEqual(await view.boundingBox(),viewBox);
  await until(() => child3.isClosed(), "the closed map window");

  // Reload: remembered, closed with the page, and reopened by one click.
  await popupFrom(page, () => viaMenu("w:deck"));
  const viewId = await view.getAttribute("data-view");
  await popupFrom(page, () => viaMenu("v:"+viewId));
  await until(() => saved().windows.deck && Object.keys(saved().views).length === 1, "both to be remembered");
  const pages = page.context().pages();
  await page.goto("about:blank"); // The address no longer holds the session's token.
  await page.goto(url);
  await until(() => pages.every(p => p === page || p.isClosed()), "the old windows to close");
  await deck.waitFor();
  await page.locator("#reopen-windows").waitFor({state:"attached"});
  assert.match(await page.locator("#notice").textContent(),/Window menu can reopen/);
  assert.ok(saved().windows.deck,"a reload does not forget it");
  await popupFrom(page, () => page.locator("#reopen-windows").evaluate(b => b.click()));

  // A script that hides its window closes it. It is separate again when asked for.
  const hidden = page.context().pages().find(p => p !== page);
  assert.ok(hidden);
  say("Hide");
  await until(async () => (await Promise.all(page.context().pages().map(p => p.locator("[data-name=deck].userwindow").count().catch(() => 0)))).every(n => !n), "deck to hide");
  assert.ok(saved().windows.deck);
  say("Show");
  await deck.waitFor();
  assert.ok(await page.locator("#reopen-windows").count());

  // A lost connection leaves it open, and it works again after a reconnect.
  const kept = await popupFrom(page, () => page.locator("#reopen-windows").evaluate(b => b.click()));
  const keptDeck = kept.locator("[data-name=deck].userwindow");
  await keptDeck.waitFor();
  const old = socket;
  old.destroy();
  await page.waitForSelector("#reconnect:enabled",{state:"attached"});
  await page.locator("#reconnect").evaluate(b => b.click());
  await until(() => socket !== old, "the reconnect");
  await page.waitForSelector("#reconnect:disabled",{state:"attached"});
  assert.ok(!kept.isClosed());
  received = "";
  await until(() => keptDeck.locator(".commandline input").isEnabled(), "the command line after a reconnect");
  await keptDeck.locator(".commandline input").fill("back");
  await keptDeck.locator(".commandline input").press("Enter");
  await got("chat back");
  // One closed while the game is disconnected is forgotten after the reconnect.
  const lost = socket;
  lost.destroy();
  await page.waitForSelector("#reconnect:enabled",{state:"attached"});
  await kept.close();
  await deck.waitFor();
  await pause(1500);
  assert.ok(saved().windows.deck,"nothing is saved without a game");
  await page.locator("#reconnect").evaluate(b => b.click());
  await until(() => socket !== lost, "the second reconnect");
  await until(() => !saved().windows.deck, "the closed window to be forgotten");
  assert.equal(await page.locator("#reopen-windows").count(),0);
  const again = await popupFrom(page, () => viaMenu("w:deck"));
  await until(() => saved().windows.deck, "the window to be remembered again");
  // Scripts that start again draw their windows again. The place is still remembered.
  say("Reset");
  await until(() => again.isClosed(), "the scripts to start again");
  await deck.waitFor();
  await page.locator("#reopen-windows").waitFor({state:"attached"});
  assert.ok(saved().windows.deck);

  // The player's limit, for windows and views together.
  await page.context().close();
  page = await open(url);
  await page.locator("[data-name=deck].userwindow").waitFor();
  say("Many");
  await page.locator('[data-own="w:w9"]').waitFor({state:"attached"});
  for (let i = 1; i <= 8; i++) await popupFrom(page, () => viaMenu("w:w"+i));
  await viaMenu("w:w9");
  await until(async () => /Up to 8/.test(await page.locator("#notice").textContent()), "the limit");
  assert.equal(page.context().pages().length,9);
  say("Few");
  await until(() => page.context().pages().length === 1, "their windows to close");

  // A blocked popup says so and changes nothing.
  await page.evaluate(() => { window.open = () => null; });
  await viaMenu("w:log");
  await until(async () => /Allow pop-ups/.test(await page.locator("#notice").textContent()), "the reason");
  assert.equal(await page.locator("#panels > [data-name=log]").count(),1);

  // A place that a page reports for earlier scripts is not remembered. The next one is.
  await page.evaluate(async () => {
    const report = (view, profile) => post({type:"ownwindow",profile,view,place:[1,2,30,40],keep:false});
    await report(77,current.profileGeneration + 1);
    await report(78,current.profileGeneration);
  });
  await until(() => saved().views[78], "a current report");
  assert.equal(saved().views[77],undefined);
  await page.evaluate(() => post({type:"ownwindow",profile:current.profileGeneration,view:78,place:null,keep:false}));
  await until(() => !saved().views[78], "the report undone");

  // The desktop app opens remembered windows itself, and is told what to do by address.
  await page.context().close();
  page = await open(url, () => {
    if (!location.hash && location.href === "about:blank") return;
    window.mistWindow = {onTop:false,pane:"",windows:true};
    window.opened = [];
    const real = window.open.bind(window);
    window.open = (address,name) => { window.opened.push(address); return real("about:blank",name); };
  });
  await until(async () => (await page.evaluate(() => window.opened)).length > 0, "a window from the app");
  for (const address of await page.evaluate(() => window.opened))
    assert.match(address,/^about:blank#mist-window=[1-8],0,\d+,\d+,-?\d+,-?\d+$/);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent("mist-own-window",{detail:[1,-300,44,555,333]})));
  await until(() => JSON.stringify(saved()).includes("[-300,44,555,333]"), "the place the app told");
  // The first load of the page can end after its windows opened. It must not close them.
  assert.equal(await page.evaluate(() => {
    window.dispatchEvent(new PageTransitionEvent("pageshow",{persisted:false}));
    return OwnWindow.outKeys().length;
  }),await page.evaluate(() => window.opened.length));
  // Shown again soon after it opened, it opens by itself once the pause is over.
  const calls = await page.evaluate(() => new Promise(done => {
    const [key] = OwnWindow.outKeys(), before = window.opened.length;
    OwnWindow.drop(key);
    setTimeout(() => update(current),100); // The state that shows it again.
    setTimeout(() => done([before,window.opened.length,OwnWindow.isOut(key)]),1500);
  }));
  assert.deepEqual(calls,[calls[0],calls[0],false]);
  await until(() => page.evaluate(count => window.opened.length === count + 1,calls[0]), "the dropped window again",15000);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent("mist-own-window",{detail:[1,-300,44,555,333]})));
  await until(() => JSON.stringify(saved()).includes("[-300,44,555,333]"), "the place again");
  // The player closes it. The app only hides it until the page has taken its contents back.
  const outNow = () => page.evaluate(() => OwnWindow.outKeys().length);
  const openNow = await outNow();
  await page.evaluate(() => window.dispatchEvent(new CustomEvent("mist-own-window",{detail:[1]})));
  assert.equal(await outNow(),openNow - 1);
  await until(() => !JSON.stringify(saved()).includes("[-300,44,555,333]"), "a closed window forgotten");

  assert.deepEqual(errors,[]);
  console.log("own windows passed");
} finally {
  await browser.close();
  child?.kill();
  server.close();
  fs.rmSync(home,{recursive:true,force:true});
}
