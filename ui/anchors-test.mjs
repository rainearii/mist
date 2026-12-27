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
    if (await predicate()) return;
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
  const script = path.join(home, "anchors.lua");
  fs.writeFileSync(script,`
    assert(addMouseEvent("inspect-text","inspectText","Inspect text","Look up selection"))
    registerAnonymousEventHandler("inspectText",function(_,key,name,x1,y1,x2,y2)
      assert(key=="inspect-text")
      if name=="main" then
        assert(x1==2 and x2==5 and y1==y2)
        send("main selected",false)
      else
        assert(name=="notes" and not x1 and not y1 and not x2 and not y2)
        assert(removeMouseEvent(key))
        send("notes inspected",false)
      end
    end)
    local notes=Geyser.MiniConsole:new{name="notes",x=20,y=175,width=220,height=60}
    notes:echo("Ship's log")
    local chat=Geyser.CommandLine:new{name="chat",x=20,y=90,width=200,height=32}
    assert(sendCmdLine("draft"))
    assert(setCommandForegroundColor(10,20,30))
    assert(setCommandBackgroundColor("chat",40,50,60,128))
    assert(addCommandLineMenuEvent("Look around","inspect"))
    assert(addCommandLineMenuEvent("chat","Read mail","mail"))
    registerAnonymousEventHandler("inspect", function()
      assert(removeCommandLineMenuEvent("Look around"))
      send("inspect",false)
    end)
    registerAnonymousEventHandler("mail", function() send("mail",false) end)
    local label = Geyser.Label:new{name="nav",x=20,y=30,width=260,height=50}
    label:echo([[<a href="send:look">Look</a> <a href="prompt:say ">Speak</a> <a href="javascript:alert(1)">Ignore</a>]])
    local said = Geyser.Label:new{name="said",x=300,y=30,width=300,height=50}
    tempRegexTrigger("^Bob: (.*)$",function() said:echo(matches[2]) end)
    tempRegexTrigger("^Ann: (.*)$",function() said:echo(escapeHtml(matches[2])) end)
    label:setClickCallback(function() send("parent button",false) end)
    label:setToolTip("Send: smile")
    label:setLinkStyle("#00ffff","#ff00ff",false)
    tempExactMatchTrigger("Reset",function() label:clearVisitedLinks() end)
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
  const page=await browser.newPage({viewport:{width:1180,height:760}});
  const errors=[];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const nav=page.locator("[data-name=nav]");
  const look=nav.getByRole("link",{name:"Look"});
  const style=()=>look.evaluate(e=>getComputedStyle(e).color);
  await look.waitFor();
  assert.equal(await nav.getByRole("link").count(),2);
  assert.equal(await nav.locator("a").count(),0);
  assert.equal(await style(),"rgb(0, 255, 255)");
  // Every link says what it does, before the script's own tooltip.
  assert.equal(await look.getAttribute("title"),"Send: look\nSend: smile");
  assert.equal(await nav.getByRole("link",{name:"Speak"}).getAttribute("title"),"Type: say \nSend: smile");
  const said=page.locator("[data-name=said]"), trap=said.getByRole("link");
  const gap=" ".repeat(300);
  socket.write(`Bob: <a href="send:give all to bob${gap}now"><span title="Send: hello">hello there</span></a>\r\n`);
  await trap.waitFor();
  assert.equal(await trap.getAttribute("title"),"Send: give all to bob[300 spaces]now");
  assert.equal(await said.locator("[title]").count(),1);
  if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"label-link.png")});
  // The keyboard shows it too, and it goes away with the focus or the link.
  const hint=page.locator(".link-hint");
  await page.locator("#line").focus();
  await trap.focus();
  await hint.waitFor();
  assert.equal(await hint.innerText(),"Send: give all to bob[300 spaces]now");
  assert.deepEqual(await hint.evaluate(e=>{
    const b=e.getBoundingClientRect(), l=e.parentElement.getBoundingClientRect();
    return [b.left>=0,b.right<=innerWidth,b.bottom<=innerHeight,b.top>=l.bottom||b.bottom<=l.top];
  }),[true,true,true,true]);
  assert.equal(await trap.evaluate(e=>e.closest(".widget").querySelectorAll("[role=link]").length),1);
  await said.getByRole("link",{name:"hello there",exact:true}).waitFor();
  if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"label-link-focus.png")});
  await page.locator("#line").focus();
  await hint.waitFor({state:"detached"});
  await trap.focus();
  await hint.waitFor();
  socket.write(`Bob: <a href="send:${"x".repeat(300)}">long</a>\r\n`);
  await said.getByRole("link",{name:"long"}).waitFor();
  await hint.waitFor({state:"detached"});
  assert.equal(await trap.getAttribute("title"),"Send (300 characters): "+"x".repeat(300));
  // Hidden characters make a link plain text, as in links from the game.
  socket.write('Bob: <a href="send:look\u202eknurd">odd</a>\r\n');
  await until(async()=>await said.innerText()==="odd");
  assert.equal(await trap.count(),0);
  const markup='<a href="send:give all to bob">it\'s & <b>here</b></a>';
  socket.write(`Ann: ${markup}\r\n`);
  await until(async()=>await said.innerText()===markup);
  assert.equal(await trap.count(),0);
  await page.evaluate(()=>{ const line=document.querySelector("#line"); line.focus(); line.select(); });
  assert.deepEqual(await page.locator("#line").evaluate(e=>[e.value,e.selectionStart,e.selectionEnd]),["draft",0,5]);
  assert(!received.includes("draft"));
  await look.press("Shift+Enter");
  await look.dispatchEvent("keydown",{key:"Enter",repeat:true});
  await look.click();
  await until(()=>received.includes("look\r\n"));
  await until(async()=>await style()==="rgb(255, 0, 255)");
  await nav.getByRole("link",{name:"Speak"}).press("Enter");
  await until(async()=>await page.locator("#line").inputValue()==="say ");
  socket.write("Reset\r\n");
  await until(async()=>await style()==="rgb(0, 255, 255)");
  const line=page.locator("#line"), chat=page.locator("[data-name=chat] input");
  assert.equal(await line.evaluate(e=>getComputedStyle(e).color),"rgb(10, 20, 30)");
  assert.equal(await chat.evaluate(e=>getComputedStyle(e).backgroundColor),"rgba(40, 50, 60, 0.5)");
  const popup=page.locator("#link-menu");
  await line.click({button:"right"});
  assert(await popup.isVisible());
  await line.click();
  assert(!await popup.isVisible());
  await line.click({button:"right"});
  await page.getByRole("menuitem",{name:"Look around"}).press("Enter");
  await until(()=>received.includes("inspect\r\n"));
  await until(async()=>await line.getAttribute("aria-haspopup")===null);
  assert.equal(await line.inputValue(),"say ");
  await chat.click({button:"right"});
  await page.getByRole("menuitem",{name:"Read mail"}).click();
  await until(()=>received.includes("mail\r\n"));
  socket.write("🐟Port\r\n");
  const row=page.locator("#log span").filter({hasText:"🐟Port"});
  await row.evaluate(node=>{
    const range=document.createRange();
    range.setStart(node.firstChild,2);
    range.setEnd(node.firstChild,6);
    const selection=getSelection();
    selection.removeAllRanges();
    selection.addRange(range);
    node.dispatchEvent(new MouseEvent("contextmenu",{bubbles:true,cancelable:true}));
  });
  const inspect=page.getByRole("menuitem",{name:"Inspect text"});
  assert.equal(await inspect.getAttribute("title"),"Look up selection");
  await inspect.press("Enter");
  await until(()=>received.includes("main selected\r\n"));
  await page.locator("[data-name=notes]").click({button:"right"});
  await inspect.click();
  await until(()=>received.includes("notes inspected\r\n"));
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#line[type=password]");
  await until(async()=>await nav.getByRole("link").count()===0);
  await until(async()=>await chat.getAttribute("aria-haspopup")===null);
  assert.equal(received.split("look\r\n").length-1,1);
  assert(!received.includes("parent button"));
  assert.deepEqual(errors,[]);
  console.log("Label link commands, prefill, visited styles, command menus, colors and password guards passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
