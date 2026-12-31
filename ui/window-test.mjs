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

async function until(predicate) {
  for (let i = 0; i < 200; i++) {
    if (predicate()) return;
    await pause(50);
  }
  throw Error("Timed out waiting for loopback client");
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-console-"));
const server = net.createServer();
let child;
try {
  const script = path.join(home, "windows.lua");
  fs.writeFileSync(script,`
    registerAnonymousEventHandler("sysMainWindowClassChanged",function()
      local info=getMainWindowInfo()
      send("view "..info.pointer.." "..info.orientation.." "..info.widthClass.." "..info.devicePixelRatio,false)
    end)
    assert(openUserWindow("startup"))
    echoUserWindow("startup","First log")
    local deck = Geyser.UserWindow:new{name="deck",titleText="Captain",x=15,y=18,width=290,height=210}
    echoUserWindow("deck","Port channel")
    local btn = Geyser.Label:new({name="cargo",x=5,y=50,width="50%",height=30},deck)
    btn:echo("Cargo")
    btn:setClickCallback(function() send("cargo",false) end)
    enableCommandLine("deck")
    setCmdLineAction("deck",function(s) send("chat "..s,false) end)
    local mini=Geyser.MiniConsole:new({name="crew",x=4,y=92,width=150,height=84},deck)
    enableCommandLine("crew")
    enableScrolling("crew")
    tempExactMatchTrigger("Crew list",function()
      for i=0,63 do echo("crew","Sailor "..i.."\\n") end
    end)
    tempExactMatchTrigger("Another sailor",function() echo("crew","Sailor 64\\n") end)
    tempExactMatchTrigger("Last sailor",function() echo("crew","Sailor 65\\n") end)
    tempExactMatchTrigger("New sailor",function() echo("crew","Sailor 66\\n") end)
    addCmdLineSuggestion("crew","seafaring")
    setCmdLineAction("crew",function(s)
      echo("crew",s.." processed")
      send("crew "..s,false)
    end)
    tempExactMatchTrigger("Undock crew",function() assert(setWindow("main","crew",320,92,true)) end)
    tempExactMatchTrigger("Return crew",function() assert(setWindow("deck","crew",4,92,true)) end)
    tempExactMatchTrigger("Show",function() showWindow("deck") end)
    tempExactMatchTrigger("Fleet",function()
      local charts=Geyser.UserWindow:new{name="charts",titleText="Charts",docked=true,dockPosition="left"}
      echoUserWindow("charts","Soundings")
      enableCommandLine("charts")
      setCmdLineAction("charts",function(s) send("chart "..s,false) end)
    end)
    tempExactMatchTrigger("Depths",function() echoUserWindow("deck","New depths") end)
  `);
  let socket, diagnostics="", received="";
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => received += bytes.toString());
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  child = spawn(binary, ["127.0.0.1",String(server.address().port),"--web","--home",home,"--script",script],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
  const page=await browser.newPage({viewport:{width:1180,height:760},hasTouch:true,deviceScaleFactor:2});
  const errors=[];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const deck=page.locator("#panels .userwindow[data-name=deck]");
  await deck.waitFor();
  assert.equal(await deck.getAttribute("aria-label"),"Captain");
  assert.match(await deck.innerText(),/Port channel/);
  const startup=page.locator("#panels .userwindow[data-name=startup]");
  await startup.waitFor();
  assert.match(await startup.innerText(),/First log/);
  await startup.locator(".panel-bar button").click();
  await startup.waitFor({state:"detached"});
  const cargo=deck.locator("[data-name=cargo]");
  assert.equal((await cargo.boundingBox()).width,145);
  const placement=page.locator("#panel-placement");
  const place=()=>deck.locator("select").selectOption("placement");
  const original=await deck.boundingBox();
  await place();
  await placement.waitFor();
  await placement.locator("#placement-fit").click();
  assert.equal(Number(await placement.locator("[name=width]").inputValue()),
    await page.locator("#workspace").evaluate(el=>el.clientWidth));
  await page.keyboard.press("Escape");
  assert.deepEqual(await deck.boundingBox(),original);
  // Reopen before the previous dialog's queued close event is delivered.
  await place();
  await deck.locator("select").evaluate(async select=>{
    const dialog=document.getElementById("panel-placement");
    const closed=new Promise(done=>dialog.addEventListener("close",done,{once:true}));
    dialog.close();
    select.value="placement";
    select.dispatchEvent(new Event("change",{bubbles:true}));
    if (!dialog.open) throw Error("Placement did not reopen");
    await closed;
  });
  await placement.locator("[name=left]").fill("9000");
  await placement.locator("[type=submit]").click();
  assert.ok(await placement.isVisible());
  await placement.locator("[name=width]").fill("320");
  await placement.locator("[name=height]").fill("230");
  await placement.locator("#placement-center").click();
  await placement.locator("[name=width]").press("Enter");
  await page.waitForFunction(()=>document.querySelector("#panels [data-name=cargo]").offsetWidth===160);
  const workspace=await page.locator("#workspace").boundingBox();
  const centered=await deck.boundingBox();
  assert.equal(centered.height,230);
  assert.equal(centered.x,workspace.x+Math.floor((workspace.width-320)/2));
  assert.equal(centered.y,workspace.y+Math.floor((workspace.height-230)/2));
  await place();
  for (const [key,value] of Object.entries({left:15,top:18,width:290,height:240}))
    await placement.locator("[name="+key+"]").fill(String(value));
  await placement.locator("[type=submit]").click();
  await page.waitForFunction(()=>document.querySelector("#panels [data-name=cargo]").offsetWidth===145);
  await cargo.click();
  await until(() => received.includes("cargo\r\n"));
  const field=deck.locator(":scope > .commandline input");
  const mini=deck.locator("[data-name=crew] input");
  // Reparent an active input on a server update, then emulate an older
  // WebView without atomic DOM moves on its return trip.
  await mini.fill("crew draft");
  await mini.evaluate(n=>n.setSelectionRange(2,7,"backward"));
  const selection=n=>[n===document.activeElement,n.value,n.selectionStart,n.selectionEnd,n.selectionDirection];
  socket.write("Undock crew\r\n");
  const detached=page.locator("#widgets [data-name=crew] input");
  await detached.waitFor();
  assert.deepEqual(await detached.evaluate(selection),[true,"crew draft",2,7,"backward"]);
  await page.evaluate(()=>Object.defineProperty(HTMLElement.prototype,"moveBefore",{value:undefined,configurable:true}));
  socket.write("Return crew\r\n");
  await mini.waitFor();
  assert.deepEqual(await mini.evaluate(selection),[true,"crew draft",2,7,"backward"]);
  await page.evaluate(()=>delete HTMLElement.prototype.moveBefore);
  await mini.fill("sea");
  await mini.press("Tab");
  assert.equal(await mini.inputValue(),"seafaring");
  await mini.press("Enter");
  await until(()=>received.includes("crew seafaring\r\n"));
  await deck.getByText("seafaring processed").first().waitFor();
  // An append and a rolling snapshot must preserve the selected line and
  // reading position. Scrolling back to the bottom resumes following.
  const crewOutput=deck.locator("[data-name=crew] .mini-output");
  socket.write("Crew list\r\n");
  await crewOutput.getByText("Sailor 63",{exact:true}).waitFor();
  const sailor=crewOutput.getByText("Sailor 31",{exact:true});
  const sailorTop=await sailor.evaluate(line=>{
    line.scrollIntoView({block:"start"});
    const range=document.createRange();
    range.selectNodeContents(line);
    const selection=getSelection();
    selection.removeAllRanges();
    selection.addRange(range);
    return line.getBoundingClientRect().top;
  });
  socket.write("Another sailor\r\n");
  await crewOutput.getByText("Sailor 64",{exact:true}).waitFor();
  assert.equal(await page.evaluate(()=>getSelection().toString()),"Sailor 31");
  assert.ok(Math.abs(await sailor.evaluate(line=>line.getBoundingClientRect().top)-sailorTop)<=1);
  await crewOutput.evaluate(out=>{
    getSelection().removeAllRanges();
    out.scrollTop=out.scrollHeight;
  });
  socket.write("Last sailor\r\n");
  await crewOutput.getByText("Sailor 65",{exact:true}).waitFor();
  assert.ok(await crewOutput.evaluate(out=>out.scrollHeight-out.scrollTop-out.clientHeight<=1));
  await mini.fill("sea");
  await mini.press("ArrowUp");
  assert.equal(await mini.inputValue(),"seafaring");
  await mini.press("ArrowDown");
  assert.equal(await mini.inputValue(),"sea");
  await mini.fill("mind the shoal");
  await mini.press("ArrowUp");
  assert.equal(await mini.inputValue(),"mind the shoal");
  const search=page.locator("#widget-search");
  const query=search.locator("input");
  await mini.press("Control+f");
  await query.fill("mind the shoal");
  assert.equal(await search.getByRole("status").textContent(),"0 matching lines");
  assert.ok(await search.getByRole("button",{name:"Next"}).isDisabled());
  await query.fill(".*");
  assert.equal(await search.getByRole("status").textContent(),"0 matching lines");
  await query.fill("sAiLoR");
  const currentMatch=search.locator(".widget-hits [aria-current=true]");
  assert.equal(await currentMatch.locator("mark").textContent(),"Sailor");
  const firstHit=await currentMatch.textContent();
  await query.press("ArrowUp");
  assert.equal(await currentMatch.textContent(),"Sailor 65");
  await search.getByRole("button",{name:"Next"}).click();
  assert.equal(await currentMatch.textContent(),firstHit);
  socket.write("New sailor\r\n");
  await crewOutput.getByText("Sailor 66",{exact:true}).waitFor();
  assert.match(await search.getByRole("status").textContent(),/scrolled out/);
  assert.equal(await currentMatch.count(),0);
  await query.press("Enter");
  assert.ok(await query.isVisible());
  await search.getByRole("button",{name:"Previous"}).click();
  assert.equal(await currentMatch.textContent(),"Sailor 65");
  await query.press("ArrowDown");
  assert.notEqual(await currentMatch.textContent(),firstHit);
  assert.notEqual(await currentMatch.textContent(),"Sailor 66");
  await query.fill("sAiLoR 31");
  assert.equal(await search.getByRole("status").textContent(),"1 matching line");
  await query.press("Enter");
  await search.waitFor({state:"detached"});
  assert.equal(await page.evaluate(()=>getSelection().toString()),"Sailor 31");
  assert.ok(await sailor.evaluate(line=>{
    const box=line.closest(".mini-output").getBoundingClientRect();
    return line.getBoundingClientRect().top>=box.top && line.getBoundingClientRect().bottom<=box.bottom;
  }));
  assert.equal(await mini.inputValue(),"mind the shoal");
  assert.ok(!received.includes("sAiLoR"));
  await deck.locator("select").selectOption("find");
  await query.fill("Sailor");
  assert.equal(await search.getByRole("status").textContent(),"0 matching lines");
  await query.fill("channel");
  await search.getByRole("button",{name:"Port channel"}).click();
  await search.waitFor({state:"detached"});
  assert.equal(await deck.locator("select").inputValue(),"floating");
  await field.press("ArrowUp");
  assert.equal(await field.inputValue(),"");
  await field.fill("hello");
  await field.press("Enter");
  await until(() => received.includes("chat hello\r\n"));
  const handle=await deck.locator(".panel-scale").boundingBox();
  await page.mouse.move(handle.x+10,handle.y+10);
  await page.mouse.down();
  await page.mouse.move(handle.x+90,handle.y+50);
  await page.mouse.up();
  await page.waitForFunction(() => document.querySelector("#panels [data-name=cargo]").offsetWidth===185);
  await field.fill(" private");
  await field.press("Enter");
  await until(()=>received.includes("chat  private\r\n"));
  await field.fill("draft");
  await field.press("ArrowUp");
  assert.equal(await field.inputValue(),"draft");
  await field.fill("he");
  await field.press("ArrowUp");
  assert.equal(await field.inputValue(),"hello");
  await field.press("ArrowDown");
  assert.equal(await field.inputValue(),"he");
  await place();
  socket.write(Buffer.from([255,251,1]));
  await placement.waitFor({state:"hidden"});
  await page.waitForFunction(()=>document.querySelector("[data-name=crew] input").disabled);
  assert.equal(await mini.inputValue(),"");
  socket.write(Buffer.from([255,252,1]));
  await page.waitForFunction(()=>!document.querySelector("[data-name=crew] input").disabled);
  await mini.press("ArrowUp");
  assert.equal(await mini.inputValue(),"");
  await field.press("ArrowUp");
  assert.equal(await field.inputValue(),"");
  await mini.press("Control+f");
  await query.fill("Sailor 31");
  socket.write(Buffer.from([255,251,1]));
  await search.waitFor({state:"detached"});
  socket.write(Buffer.from([255,252,1]));
  await page.waitForFunction(()=>!document.querySelector("[data-name=crew] input").disabled);
  await field.fill("draft");
  const initial=await page.locator("#surface").boundingBox();
  await deck.locator("select").selectOption("left");
  await page.waitForFunction(() => document.getElementById("surface").offsetLeft>0);
  assert.ok((await page.locator("#surface").boundingBox()).width<initial.width);
  assert.equal(await field.inputValue(),"draft");
  const divider=page.getByRole("separator",{name:"Resize left windows"});
  const normalWidth=(await deck.boundingBox()).width;
  await divider.press("ArrowRight");
  assert.equal((await deck.boundingBox()).width,normalWidth+10);
  const grip=await divider.boundingBox();
  await page.mouse.move(grip.x+3,grip.y+30);
  await page.mouse.down();
  await page.mouse.move(grip.x+43,grip.y+30);
  assert.equal((await deck.boundingBox()).width,normalWidth+10);
  await page.mouse.up();
  assert.equal((await deck.boundingBox()).width,normalWidth+50);
  assert.equal(await field.inputValue(),"draft");
  await divider.press("Enter");
  assert.equal((await deck.boundingBox()).width,normalWidth);
  const focusLog = page.locator("#menu-console");
  await focusLog.evaluate(button=>button.click());
  await deck.waitFor({state:"hidden"});
  assert.equal((await page.locator("#surface").boundingBox()).width,initial.width);
  await focusLog.evaluate(button=>button.click());
  await deck.waitFor();
  assert.equal(await field.inputValue(),"draft");
  assert.equal(await deck.locator("select").inputValue(),"left");
  await deck.locator(".panel-bar button").click();
  await deck.waitFor({state:"detached"});
  assert.equal((await page.locator("#surface").boundingBox()).width,initial.width);
  await page.click("#window-menu summary");
  assert.equal(await page.locator("#panel-heading").textContent(),"Dockable script windows");
  assert.equal(await page.locator("#panel-choices button:not([data-own])").count(),2);
  const captain = page.locator("#panel-choices button:not([data-own])").filter({hasText:"Captain"});
  assert.match(await captain.innerText(),/Reopen/);
  await captain.click();
  await deck.waitFor();
  assert.match(await deck.innerText(),/Port channel/);
  await deck.locator(".panel-bar button").click();
  await deck.waitFor({state:"detached"});
  socket.write("Show\r\n");
  await deck.waitFor();
  assert.equal(await field.inputValue(),"");
  assert.equal(await deck.locator("select").inputValue(),"left");
  socket.write("Fleet\r\n");
  const charts=page.locator("#panels .userwindow[data-name=charts]");
  await charts.waitFor();
  const strip=page.locator(".panel-strip[data-side=left]");
  const tabs=strip.getByRole("tab");
  const chartField=charts.locator(".commandline input");
  await field.fill("draft on deck");
  await chartField.fill("plot course");
  const splitHeight=(await deck.boundingBox()).height;
  await strip.getByText("Tabs",{exact:true}).click();
  await tabs.filter({hasText:"Charts"}).click();
  await focusLog.evaluate(button=>button.click());
  await page.click("#window-menu summary");
  await captain.click();
  await deck.waitFor();
  await tabs.filter({hasText:"Captain"}).focus();
  await charts.waitFor({state:"hidden"});
  assert.ok((await deck.boundingBox()).height>splitHeight);
  assert.equal(await field.inputValue(),"draft on deck");
  await page.keyboard.press("ArrowRight");
  await charts.waitFor();
  assert.equal(await chartField.inputValue(),"plot course");
  assert.equal(await tabs.filter({hasText:"Charts"}).getAttribute("aria-selected"),"true");
  await chartField.focus();
  socket.write("Depths\r\n");
  await page.waitForFunction(()=>document.querySelector("[data-name=deck]").textContent.includes("New depths"));
  assert.equal(await chartField.evaluate(n=>document.activeElement===n),true);
  await chartField.press("Enter");
  await until(()=>received.includes("chart plot course\r\n"));
  await page.setViewportSize({width:480,height:850});
  await until(() => received.includes("view coarse portrait compact 2"));
  assert.ok(await charts.isVisible());
  await tabs.filter({hasText:"Charts"}).press((await tabs.first().textContent())==="Captain" ? "Home" : "End");
  await deck.waitFor();
  assert.match(await deck.innerText(),/New depths/);
  assert.equal(await field.inputValue(),"draft on deck");
  await strip.getByText("Split",{exact:true}).click();
  await charts.waitFor();
  await strip.getByText("Tabs",{exact:true}).click();
  await tabs.filter({hasText:"Captain"}).click();
  await deck.locator(".panel-bar button").click();
  await strip.waitFor({state:"detached"});
  await charts.waitFor();
  assert.equal(await charts.getAttribute("role"),"region");
  socket.write("Show\r\n");
  await tabs.filter({hasText:"Captain"}).click();
  assert.equal(await field.inputValue(),"");
  await deck.locator("select").selectOption("floating");
  await strip.waitFor({state:"detached"});
  assert.ok(await charts.isVisible() && await deck.isVisible());
  // A horizontal group divides width rather than height. Switching edges
  // must not cause a stale selection on a different side.
  await page.setViewportSize({width:1180,height:760});
  await charts.locator("select").selectOption("top");
  await deck.locator("select").selectOption("top");
  const top=page.locator(".panel-strip[data-side=top]");
  await top.waitFor();
  const topGrip=page.getByRole("separator",{name:"Resize top windows"});
  const normalHeight=(await charts.boundingBox()).height;
  await topGrip.press("ArrowDown");
  for (const panel of [charts,deck]) assert.equal((await panel.boundingBox()).height,normalHeight+10);
  await topGrip.dblclick();
  assert.equal((await charts.boundingBox()).height,normalHeight);
  const splitWidth=(await charts.boundingBox()).width;
  await top.getByText("Tabs",{exact:true}).click();
  await top.getByRole("tab",{name:"Charts"}).click();
  assert.ok((await charts.boundingBox()).width>splitWidth);
  assert.equal(await deck.isVisible(),false);
  await charts.locator("select").selectOption("right");
  await top.waitFor({state:"detached"});
  assert.ok(await deck.isVisible() && await charts.isVisible());
  assert.deepEqual(errors,[]);
  console.log("User window, resize, split and tabbed docking, command, child click and reopen checks passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
