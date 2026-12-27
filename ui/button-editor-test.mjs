// Build the Rust binary first. Set CHROMIUM to a local executable.
// SHOTS=<directory> also saves pictures of the editor and the finished bar.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";
import { quit } from "./quit.mjs";

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-buttons-"));
// A button from the form that older versions had. It is a script and stays one.
const old = `-- M*st toolbar
local label = "Old one"
local command = "old-command"
MistButtons = MistButtons or {}
local old = MistButtons[label]
if old then
  killAnonymousEventHandler(old.handler)
  removeCommand(old.id)
end
local id = assert(addCommand{name=label, surfaces="toolbar"})
local handler = registerAnonymousEventHandler("sysCommandClicked", function(_, clicked)
  if clicked == id and isActive("Button · "..label, "script", true) == 1 then
    send(command, false)
  end
end)
MistButtons[label] = {id=id,handler=handler}`;
const script = path.join(home,"old.lua");
fs.writeFileSync(script,`if exists("Button · Old one","script")==0 then
permScript("Button · Old one","",[==[${old}]==])
enableScript("Button · Old one")
end`);
const game = net.createServer();
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
let child, socket, received = "", diagnostic = "";
const errors = [];
async function until(check,message) {
  for (let i=0;i<200;i++) {
    if (check()) return;
    await pause(50);
  }
  throw Error(message);
}
async function start() {
  const peer = once(game,"connection");
  diagnostic = received = "";
  child = spawn(binary,["127.0.0.1",String(game.address().port),"--web","--no-browser","--home",path.join(home,"profile"),"--script",script],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk=>diagnostic+=chunk);
  await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostic),"No console");
  [socket] = await peer;
  socket.on("error",()=>{});
  socket.on("data",chunk=>received+=chunk.toString("latin1"));
  const page = await browser.newPage({viewport:{width:1100,height:760}});
  page.setDefaultTimeout(6000);
  page.on("pageerror",error=>errors.push(error));
  await page.goto(diagnostic.match(/Console: (\S+)/)[1]);
  await page.locator("#line:enabled").waitFor();
  return page;
}
try {
  game.listen(0,"127.0.0.1");
  await once(game,"listening");
  let page = await start();
  const editor = page.locator("#automation-editor");
  const label = name => editor.getByLabel(name,{exact:true});
  const row = name => page.locator("#ae-tree").getByRole("button",{name});
  const shot = name => process.env.SHOTS && page.screenshot({path:path.join(process.env.SHOTS,name+".png")});
  const open = async () => {
    await page.press("#line","Alt+e");
    await page.click("#ae-show-buttons");
  };
  const close = async () => {
    await page.click("#ae-close");
    await editor.waitFor({state:"detached"});
  };
  const save = async (message=/Saved and applied/) => {
    await page.click("#ae-save");
    await page.waitForFunction(text=>new RegExp(text).test(document.querySelector("#ae-message").textContent),message.source);
  };
  const sent = async command => {
    await until(()=>received.includes(command+"\r\n"),"Not sent: "+command);
    received = "";
  };

  // The old form's button still works.
  await page.locator("#addon-buttons button",{hasText:"Old one"}).click();
  await sent("old-command");

  // By mouse: a bar of two rows with a push-down button and a menu.
  await open();
  await page.click("#ae-add");
  assert.deepEqual(await page.locator("#ae-tree button").allTextContents(),["▰New button bar","●New button"]);
  assert.ok(await label("Enabled").isChecked(),"A new button is on once saved");
  assert.deepEqual(await label("Parent").locator("option").allTextContents(),["#1 [Group] New button bar"]);
  await page.click("#ae-undo");
  assert.equal(await page.locator("#ae-tree button").count(),0,"Undo left the new bar behind");
  await page.click("#ae-redo");
  await page.fill("#ae-name","Follow");
  await label("Push-down button (stays on until the next click)").check();
  await label("Command when pressed down").fill("follow leader");
  await label("Command when released").fill("follow none");
  await label("Icon (up to three text symbols)").fill("⚑");
  await label("Style sheet").fill("background-color: #245578; color: white");
  await page.fill("#ae-source",'send("state "..getButtonState(),false)');
  await label("Enabled").check();
  await row("New button bar").click();
  assert.equal(await page.locator("#ae-source").count(),0,"A bar never runs Lua");
  await page.fill("#ae-name","Party");
  await label("Rows").fill("2");
  await page.click("#ae-group");
  assert.equal(await page.inputValue("#ae-name"),"New menu");
  await page.fill("#ae-name","Orders");
  await page.fill("#ae-source",'send("orders opened",false)');
  await page.click("#ae-add");
  await page.fill("#ae-name","Assist");
  await label("Command").fill("assist");
  await label("Enabled").check();
  // A menu inside the menu.
  await row("Orders").click();
  await page.click("#ae-group");
  await page.fill("#ae-name","Spells");
  await page.click("#ae-add");
  await page.fill("#ae-name","Heal");
  await page.fill("#ae-source",'error("no mana")');
  await label("Enabled").check();
  await save();
  await row("Follow").click();
  await shot("button-editor");
  await row("Party").click();
  await shot("button-bar-editor");

  // Search, limits, duplicate, move and delete.
  await page.keyboard.press("Control+Shift+F");
  await page.keyboard.type("follow none");
  await page.keyboard.press("Enter");
  assert.equal(await page.inputValue("#ae-name"),"Follow");
  await page.click("#ae-duplicate");
  assert.equal(await page.inputValue("#ae-name"),"Follow copy");
  assert.ok(!await label("Enabled").isChecked());
  await page.click("#ae-up");
  await page.click("#ae-undo");
  await page.click("#ae-undo");
  await row("Party").click();
  await label("Rows").fill("100");
  await page.click("#ae-save");
  assert.match(await page.innerText("#ae-message"),/1 to 99 rows/);
  await label("Rows").fill("2");
  await label("Empty places before the first button").fill("2");
  await page.click("#ae-save");
  assert.match(await page.innerText("#ae-message"),/fewer empty places/);
  await label("Empty places before the first button").fill("1");
  await save();
  await page.click("#ae-delete");
  assert.match(await page.innerText("#ae-message"),/Everything inside it is deleted too \(5\)/);
  await page.click("#ae-accept");
  assert.equal(await page.locator("#ae-tree button").count(),0);
  await page.click("#ae-undo");
  assert.equal(await page.locator("#ae-tree button").count(),6);
  await close();

  // The finished bar, without a reconnect.
  const party = page.locator('#buttons-0 [aria-label="Party"]');
  const follow = party.getByRole("button",{name:"Follow"});
  const orders = party.getByRole("button",{name:"Orders"});
  assert.equal(await follow.textContent(),"⚑ Follow");
  assert.equal(await follow.evaluate(n=>getComputedStyle(n).backgroundColor),"rgb(36, 85, 120)");
  const places = await party.evaluate(bar=>[...bar.querySelectorAll(":scope > button")].map(n=>[n.style.gridRow,n.style.gridColumn].map(parseFloat)));
  assert.deepEqual(places,[[2,1],[1,2]],"Two rows, first place empty");
  await follow.click();
  await until(()=>received.includes("state"),"The button's Lua did not run");
  assert.equal(received,"follow leader\r\nstate 2\r\n");
  received = "";
  await page.waitForSelector('#buttons-0 button[aria-pressed=true]');
  await follow.click();
  await until(()=>received.includes("state"),"The button's Lua did not run");
  assert.equal(received,"follow none\r\nstate 1\r\n");
  received = "";
  const menu = page.getByRole("dialog",{name:"Orders"});
  await orders.click();
  await sent("orders opened");
  await menu.getByRole("button",{name:"Spells"}).click();
  await shot("button-bar");
  await menu.getByRole("button",{name:"Heal"}).click();
  await menu.waitFor({state:"hidden"});
  await orders.click();
  await menu.getByRole("button",{name:"Assist"}).click();
  await sent("assist");

  // An error leads back to its button.
  await page.waitForFunction(()=>current.errors?.some(e=>e.includes("no mana")) ?? true);
  await page.click("#log-menu summary");
  await page.locator("#show-errors").click();
  await page.getByRole("button",{name:"Open button"}).first().click();
  await page.waitForSelector("#ae-source");
  assert.equal(await page.inputValue("#ae-name"),"Heal");

  // Off with its bar.
  await row("Party").click();
  await label("Enabled").uncheck();
  await save();
  await close();
  await party.waitFor({state:"detached"});

  // By keyboard only: another bar, on the left, with a menu and a push-down button.
  const press = key => page.keyboard.press(key);
  const active = () => page.evaluate(()=>{
    const n = document.activeElement;
    return n.getAttribute("aria-label") || n.textContent;
  });
  const tab = async name => {
    for (let i=0;i<120;i++) {
      if (await active()===name) return;
      await press("Tab");
    }
    throw Error("Tab never reached "+name);
  };
  const type = async (name,text) => {
    await tab(name);
    await press("Control+a");
    await page.keyboard.type(text);
  };
  await page.focus("#line");
  await press("Alt+e");
  await page.waitForSelector("#ae-tree");
  await tab("Buttons");
  await press("Enter");
  // Nothing outside a bar is offered: the new group goes into the selected bar.
  await tab("New group");
  await press("Enter");
  await tab("Parent");
  await press("Home");
  assert.equal(await label("Parent").inputValue(),"");
  await type("Name","Travel");
  await tab("Position");
  await press("ArrowDown");
  assert.equal(await active(),"Position","The field lost the focus");
  await tab("Orientation");
  await press("ArrowDown");
  await tab("New button");
  await press("Enter");
  await type("Name","Run");
  await tab("Push-down button (stays on until the next click)");
  await press("Space");
  await type("Command when pressed down","run");
  await type("Command when released","walk");
  await row("Travel").focus();
  await press("Enter");
  await tab("New group");
  await press("Enter");
  await type("Name","Places");
  await tab("New button");
  await press("Enter");
  await type("Name","Inn");
  await type("Command","go inn");
  await press("Control+s");
  await page.waitForFunction(()=>/Saved and applied/.test(document.querySelector("#ae-message").textContent));
  await press("Escape");
  await editor.waitFor({state:"detached"});
  const travel = page.locator('#buttons-1 [aria-label="Travel"]');
  const run = travel.getByRole("button",{name:"Run"}), spots = travel.getByRole("button",{name:"Places"});
  await tab("Run");
  await press("Enter");
  await sent("run");
  await page.waitForSelector('#buttons-1 button[aria-pressed=true]');
  assert.equal(await active(),"Run","The focus was lost with the new state");
  await press("Space");
  await sent("walk");
  await tab("Places");
  await press("Enter");
  await tab("Inn");
  await press("Enter");
  await sent("go inn");

  // Import from Mudlet.
  await open();
  await page.click("#ae-import");
  const review = page.locator("#ae-import-review");
  const add = review.getByRole("button",{name:"Add bars"});
  for (const [bad,why] of [['<!DOCTYPE x [<!ENTITY a "b">]><MudletPackage/>',/unsupported/],["<MudletPackage>",/Expected/],["<world/>",/Expected/],
    ['<MudletPackage><ActionPackage>'+"<ActionGroup><name>a</name>".repeat(66)+"</ActionGroup>".repeat(66)+'</ActionPackage></MudletPackage>',/nested/],
    ['<MudletPackage><ActionPackage>'+"<Action/>".repeat(513)+'</ActionPackage></MudletPackage>',/The file has more than 512/],
    // Fits alone, but not beside the buttons that are there.
    ['<MudletPackage><ActionPackage><ActionGroup>'+"<Action/>".repeat(511)+'</ActionGroup></ActionPackage></MudletPackage>',/A profile can have up to 512/]]) {
    await review.getByLabel("Copied XML").fill(bad);
    await add.click();
    assert.match(await review.getByRole("status").innerText(),why);
  }
  await review.getByLabel("Copied XML").fill(`<?xml version="1.0"?><!DOCTYPE MudletPackage><MudletPackage version="1.001"><ActionPackage>
    <ActionGroup isActive="yes" isFolder="yes" isPushButton="no"><name>From Mudlet</name><location>3</location><orientation>1</orientation>
      <buttonColumn>2</buttonColumn>
      <ActionGroup isActive="yes" isFolder="yes"><name>Bag</name>
        <Action isActive="yes" isPushButton="yes"><name>&lt;b&gt;Belt</name><script>send("belt \uFFFC\u2407"..getButtonState(),false)</script>
          <commandButtonDown>open belt</commandButtonDown><commandButtonUp>close belt</commandButtonUp></Action>
      </ActionGroup>
      <Action isActive="yes"><name>Two</name><commandButtonDown>one\ntwo</commandButtonDown></Action>
    </ActionGroup></ActionPackage></MudletPackage>`);
  await add.click();
  assert.match(await page.innerText("#ae-message"),/4 entries added.*several lines.*Two/);
  assert.equal(await page.inputValue("#ae-name"),"From Mudlet");
  assert.ok(await label("Enabled").isChecked(),"An imported bar must be on");
  assert.equal(await label("Position").inputValue(),"2");
  assert.equal(await label("Columns").inputValue(),"2");
  await save();
  await close();
  const mudlet = page.locator('#buttons-2 [aria-label="From Mudlet"]');
  await mudlet.getByRole("button",{name:"Bag"}).click();
  await page.getByRole("dialog",{name:"Bag"}).getByRole("button",{name:"<b>Belt"}).click();
  await until(()=>received.includes("belt \x072\r\n"),"The imported Lua did not run");
  assert.ok(received.startsWith("open belt\r\n"));

  // Nothing is sent during a password prompt or without a connection.
  received = "";
  await spots.click();
  const places2 = page.getByRole("dialog",{name:"Places"});
  await places2.waitFor();
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#line[type=password]");
  await places2.waitFor({state:"hidden"});
  assert.ok(await run.isDisabled());
  assert.ok(await spots.isDisabled());
  // Not from a page that skips its own check either.
  const button = await run.getAttribute("data-button");
  await page.evaluate(id=>post({type:"button",id}).catch(()=>{}),Number(button));
  await pause(300);
  assert.ok(!/run|walk/.test(received),"A button was sent during a password prompt");
  socket.write(Buffer.from([255,252,1]));
  await page.waitForSelector("#line:not([type=password])");
  await run.click();
  await sent("run");

  // All of it is there after a restart, with the push-down button released.
  let exited = once(child,"exit");
  await page.close();
  await quit(diagnostic);
  await exited;
  page = await start();
  const again = page.locator('#buttons-1 [aria-label="Travel"]').getByRole("button",{name:"Run",pressed:false});
  await again.waitFor();
  assert.equal(await page.locator("#buttons-0 .legacy-bar").count(),0,"The bar that is off came back");
  await again.click();
  await sent("run");
  socket.destroy();
  await page.waitForFunction(()=>[...document.querySelectorAll("#buttons-1 button")].every(n=>n.disabled));
  assert.deepEqual(errors,[]);
  console.log("Button bars, menus, push-down buttons, import and guards passed");
} finally {
  child?.kill();
  socket?.destroy();
  game.close();
  await browser.close();
  fs.rmSync(home,{recursive:true,force:true});
}
