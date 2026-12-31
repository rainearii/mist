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
  const script = path.join(home, "scroll.lua");
  fs.writeFileSync(script,`
    assert(createMiniConsole("chat",10,10,300,110))
    showWindow("chat")
    for i=1,450 do
      echo("Main-"..i.."!\\n")
      echo("chat","Mini-"..i.."!\\n")
    end
    enableTimeStamps("main")
    enableTimeStamps("chat")
    disableScrollBar("main")
    scrollTo(2)
    scrollTo("chat",1)
    tempExactMatchTrigger("Cover",function()
      local w,h=getMainWindowSize()
      local area=addAreaName("Coast")
      addRoom(1,area); centerview(1)
      createMapper(w-400,h-300,400,300)
      createLabel("cover",w-200,h-100,200,100,1)
      setLabelClickCallback("cover",function() end)
    end)
    tempExactMatchTrigger("Linked",function() echoLink("Go east","send('east')","Walk") echo("\\n") end)
    tempExactMatchTrigger("Again",function() scrollTo("chat",1) end)
    tempExactMatchTrigger("Resume",function() scrollTo("chat") end)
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
  await page.locator("#latest").waitFor();
  const log=page.locator("#log");
  const mini=page.locator("[data-name=chat]");
  await mini.waitFor();
  assert.match(await log.textContent(),/\d\d:\d\d:\d\d\.\d{3} Main-3!$/);
  assert.match(await mini.textContent(),/\d\d:\d\d:\d\d\.\d{3} Mini-2!$/);
  assert.equal(await log.evaluate(node=>getComputedStyle(node).scrollbarWidth),"none");
  // Middle click brings the newest rows of the console under the pointer, also those not sent yet, and no others.
  await mini.click({button:"middle"});
  await page.waitForFunction(()=>document.querySelector("[data-name=chat]").textContent.includes("Mini-450!"));
  const gap = node => node.evaluate(node=>node.scrollHeight-node.scrollTop-node.clientHeight);
  assert.ok(await gap(mini)<=3);
  assert.match(await log.textContent(),/ Main-3!$/);
  await mini.hover();
  await page.mouse.wheel(0,-200);
  await page.waitForFunction(()=>{const n=document.querySelector("[data-name=chat]"); return n.scrollHeight-n.scrollTop-n.clientHeight>100;});
  await mini.click({button:"middle",modifiers:["Control"]});
  assert.ok(await gap(mini)>100,"another click than the chosen one scrolled");
  await mini.click({button:"middle"});
  assert.ok(await gap(mini)<=3);
  socket.write("Again\r\n");
  await page.waitForFunction(()=>document.querySelector("[data-name=chat]").textContent.match(/Mini-2!$/));
  socket.write("Resume\r\n");
  await page.waitForFunction(()=>document.querySelector("[data-name=chat]").textContent.includes("Mini-450!"));
  assert.ok(!(await log.textContent()).includes("Resume"));
  await page.locator("#latest").click();
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Resume"));
  // The initial snapshot is limited to 200 rows. Paging from a frozen
  // view must still start at its first visible row after new text arrives.
  await page.waitForFunction(()=>!document.querySelector("#scroll-older").disabled);
  await log.evaluate(node=>node.scrollTop=0);
  await page.locator("#latest").waitFor();
  socket.write("Still live\r\n");
  await page.waitForFunction(()=>document.querySelector("#scroll-older").title.endsWith("of 452"));
  assert.ok(!(await log.textContent()).includes("Still live"));
  const view = () => log.evaluate(node=>{
    const box=node.getBoundingClientRect(), pane=document.querySelector("#tail");
    // Rows behind the pane with the newest output are not on screen.
    const end=pane.hidden ? box.bottom : pane.getBoundingClientRect().top;
    const seen=[...node.children].filter(row=>{
      const at=row.getBoundingClientRect();
      return at.bottom>box.top+2 && at.top<end-1;
    }).map(row=>row.textContent.replace(/^[\d:.]+ /,""));
    return {rows:node.children.length, top:node.scrollTop, seen,
      below:node.scrollHeight-node.scrollTop-node.clientHeight};
  });
  // The newest output stays in view below the older rows, and stays live.
  const tail=page.locator("#tail");
  const newest = text => page.waitForFunction(text=>{
    const pane=document.querySelector("#tail"), box=pane.getBoundingClientRect();
    const row=pane.lastElementChild, at=row?.getBoundingClientRect();
    return !pane.hidden && row?.textContent.endsWith(text) && at.top>=box.top && at.bottom<=box.bottom+1;
  },text);
  await newest("Still live");
  const share=await page.evaluate(()=>document.querySelector("#tail").offsetHeight/document.querySelector("#log").clientHeight);
  assert.ok(share>.15 && share<.35,"pane takes "+share);
  assert.ok(await page.evaluate(()=>document.querySelector("#latest").getBoundingClientRect().bottom<
    document.querySelector("#tail").getBoundingClientRect().top),"the button covers new output");
  const seeing = text => page.waitForFunction(text=>{
    const log=document.querySelector("#log"), box=log.getBoundingClientRect();
    return [...log.children].some(row=>row.textContent.endsWith(text) &&
      row.getBoundingClientRect().bottom>box.top && row.getBoundingClientRect().top<box.bottom);
  },text);
  // The top arrow shows the first row, followed by a full page.
  await page.locator("#scroll-older").click();
  await seeing("Main-1!");
  let now=await view();
  assert.equal(now.top,0);
  assert.equal(now.rows,200);
  assert.ok(await page.locator("#scroll-older").isDisabled());
  // A page of old rows from the client brings the newest ones along.
  await newest("Still live");
  socket.write("While reading\r\n");
  await newest("While reading");
  assert.equal((await view()).top,0);
  // One click on the bottom arrow returns to the live end.
  await page.locator("#scroll-newer").click();
  await seeing("While reading");
  await page.waitForFunction(()=>document.querySelector("#latest").hidden);
  assert.ok(await tail.isHidden());
  now=await view();
  assert.ok(now.below<=5);
  assert.ok(await page.locator("#scroll-newer").isDisabled());
  // A small scroll up and back down resumes, without a trip past the pane.
  await log.hover();
  await page.mouse.wheel(0,-60);
  await tail.waitFor();
  await page.mouse.wheel(0,60);
  await tail.waitFor({state:"hidden"});
  assert.ok(await page.locator("#latest").isHidden());
  // Unless output arrived meanwhile: then its rows still have to pass by.
  await page.mouse.wheel(0,-60);
  await tail.waitFor();
  for (let i=0;i<20;i++) socket.write("Burst-"+i+"\r\n");
  await newest("Burst-19");
  await page.mouse.wheel(0,60);
  await pause(200);
  assert.ok(await tail.isVisible());
  // Middle click works over both parts of the log.
  await log.click({button:"middle",position:{x:600,y:60}});
  await tail.waitFor({state:"hidden"});
  assert.ok((await view()).below<=5);
  await log.hover();
  await page.mouse.wheel(0,-600);
  await tail.waitFor();
  await tail.click({button:"middle"});
  await tail.waitFor({state:"hidden"});
  assert.ok((await view()).below<=5);
  // The click is chosen with the shortcuts. A dialog scrolls too, and its text fields keep the button.
  const pick=async run=>{
    await page.evaluate(()=>document.querySelector("#display-open").click());
    await page.locator("#display").waitFor();
    await page.locator("#pref-shortcuts").click();
    await run(page.locator("#display [name=scrollClick]"));
    await page.evaluate(()=>document.querySelector("#display-form").requestSubmit());
    await page.locator("#display").waitFor({state:"hidden"});
  };
  await pick(async choice=>{
    assert.equal(await choice.inputValue(),"middle");
    await choice.selectOption("ctrlMiddle");
    await page.locator("#settings-shortcuts h2").click({button:"middle"});
    assert.ok(await page.evaluate(()=>{
      for (let n=document.querySelector("#settings-shortcuts h2"); n; n=n.parentElement) if (n.scrollTop>50) return true;
      return false;
    }),"the settings page stayed at its top");
  });
  await log.hover();
  await page.mouse.wheel(0,-600);
  await tail.waitFor();
  await log.click({button:"middle",position:{x:600,y:60}});
  await pause(200);
  assert.ok(await tail.isVisible());
  await log.click({button:"middle",position:{x:600,y:60},modifiers:["Control"]});
  await tail.waitFor({state:"hidden"});
  assert.ok((await page.locator("#shortcut-list").textContent()).includes("Ctrl+Middle click"));
  await pick(async choice=>{
    assert.equal(await choice.inputValue(),"ctrlMiddle");
    await page.locator("#reset-menu-keys").click();
    assert.equal(await choice.inputValue(),"middle");
  });
  await log.hover();
  await page.mouse.wheel(0,-600);
  await tail.waitFor();
  // The wheel works over the pane too.
  const from=(await view()).top;
  await tail.hover();
  await page.mouse.wheel(0,-120);
  await page.waitForFunction(from=>document.querySelector("#log").scrollTop===from-120,from);
  for (let i=0;i<9;i++) await page.mouse.wheel(0,200);
  await tail.waitFor({state:"hidden"});
  await seeing("Burst-19");
  // Find needs the whole log, and gives the pane back.
  await log.hover();
  await page.mouse.wheel(0,-300);
  await tail.waitFor();
  const reading=(await view()).seen;
  await page.locator("#menu-find").evaluate(button=>button.click());
  await tail.waitFor({state:"hidden"});
  await page.locator("#find-close").click();
  await tail.waitFor();
  assert.deepEqual((await view()).seen,reading);
  // Links, selected text and the font size work in the pane as in the log.
  socket.write("Linked\r\n");
  await newest("Go east");
  await tail.locator("button",{hasText:"Go east"}).click();
  await until(()=>received.includes("east\r\n"));
  await page.evaluate(()=>{
    const row=[...document.querySelectorAll("#tail > div")].find(row=>row.textContent.endsWith("Burst-19"));
    getSelection().selectAllChildren(row);
  });
  await tail.locator("div",{hasText:"Burst-19"}).click({button:"right"});
  await page.locator("#link-menu button",{hasText:"Copy as HTML"}).waitFor();
  await page.keyboard.press("Escape");
  const sizes=()=>page.evaluate(()=>["#log","#tail"].map(id=>{
    const node=document.querySelector(id), css=getComputedStyle(node);
    return [css.fontSize,css.lineHeight,css.fontFamily,css.color,css.backgroundColor,css.paddingLeft,node.clientWidth].join();
  }));
  let [there,here]=await sizes();
  assert.equal(here,there);
  await page.evaluate(()=>document.querySelector("#larger").click());
  await page.waitForFunction(old=>getComputedStyle(document.querySelector("#tail")).fontSize!==old,here.split(",")[0]);
  [there,here]=await sizes();
  assert.equal(here,there);
  await newest("east");
  assert.equal(await tail.evaluate(node=>getComputedStyle(node).borderTopWidth),"2px");
  // Players who dislike it turn it off, and the change applies at once.
  const choose=async on=>{
    await page.evaluate(()=>document.querySelector("#display-open").click());
    await page.locator("#display").waitFor();
    await page.evaluate(on=>{
      const box=document.querySelector("#display [name=splitScroll]");
      if (box.checked===on) throw Error("already "+on);
      box.click();
    },on);
    await page.evaluate(()=>document.querySelector("#display-form").requestSubmit());
    await page.locator("#display").waitFor({state:"hidden"});
  };
  await choose(false);
  await tail.waitFor({state:"hidden"});
  assert.ok(await page.locator("#latest").isVisible());
  await choose(true);
  await tail.waitFor();
  await page.locator("#latest").click();
  await tail.waitFor({state:"hidden"});
  // Screen by screen, every row passes by in order and no page is cut short.
  const passed=new Set();
  const number = rows => rows.map(row=>Number(row.match(/^Main-(\d+)!$/)?.[1])).filter(Boolean);
  for (const n of number(now.seen)) passed.add(n);
  for (let i=0;i<200 && !passed.has(1);i++) {
    const last=(await view()).seen[0];
    await page.locator("#line").press("Shift+PageUp");
    await page.waitForFunction(last=>{
      const log=document.querySelector("#log"), top=log.getBoundingClientRect().top;
      const row=[...log.children].find(row=>row.getBoundingClientRect().bottom>top+1);
      return row.textContent.replace(/^[\d:.]+ /,"")!==last;
    },last);
    now=await view();
    assert.equal(now.rows,200);
    for (const n of number(now.seen)) passed.add(n);
  }
  assert.deepEqual(Array.from({length:450},(_,i)=>i+1).filter(n=>!passed.has(n)),[],"rows never shown");
  // The wheel crosses into the next rows without moving the ones on screen,
  // and following resumes at the end.
  await log.evaluate(node=>node.scrollTop=node.scrollHeight);
  await seeing("Main-200!");
  const before=(await view()).seen;
  await log.hover();
  await page.mouse.wheel(0,1);
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Main-201!"));
  assert.deepEqual((await view()).seen.slice(0,5),before.slice(0,5));
  const rowsOf=()=>log.evaluate(node=>[node.firstChild.textContent,node.textContent.includes("Burst-19")]);
  for (let i=0, at=await rowsOf(); i<9 && !at[1]; i++) {
    await log.evaluate(node=>node.scrollTop=node.scrollHeight);
    await page.mouse.wheel(0,1);
    await page.waitForFunction(first=>document.querySelector("#log").firstChild.textContent!==first,at[0]);
    at=await rowsOf();
  }
  assert.ok((await rowsOf())[1],"the end comes page by page");
  await log.evaluate(node=>node.scrollTop=node.scrollHeight);
  await page.locator("#latest").waitFor();
  await pause(100);
  await page.mouse.wheel(0,1);
  await page.waitForFunction(()=>document.querySelector("#latest").hidden);
  await log.evaluate(node=>node.scrollTop=0);
  await page.waitForFunction(()=>!document.querySelector("#latest").hidden);
  await log.hover();
  const top=(await view()).seen.slice(0,5);
  // Shows the row above the first one that is there now.
  const above=()=>log.evaluate(node=>"Main-"+(node.firstChild.textContent.match(/Main-(\d+)!/)[1]-1)+"!");
  const older=text=>page.waitForFunction(text=>document.querySelector("#log").textContent.includes(text),text);
  let next=await above();
  await page.mouse.wheel(0,-1);
  await older(next);
  assert.deepEqual((await view()).seen.slice(0,5),top);
  await page.locator("#latest").click();
  await page.waitForFunction(()=>document.querySelector("#latest").hidden);
  // A finger pulling down at the top loads older rows too.
  await log.evaluate(node=>node.scrollTop=0);
  await page.locator("#latest").waitFor();
  next=await above();
  await log.evaluate(node=>{
    for (const [type,clientY] of [["touchstart",100],["touchmove",105],["touchmove",130]])
      node.dispatchEvent(new TouchEvent(type,{touches:[new Touch({identifier:1,target:node,clientX:50,clientY})]}));
  });
  await older(next);
  await page.locator("#latest").click();
  await page.waitForFunction(()=>document.querySelector("#latest").hidden);
  // A package map or label over the corner must not swallow the click.
  socket.write("Cover\r\n");
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Cover"));
  await page.locator("[data-name=cover]").waitFor();
  await page.locator("#embedded-map").waitFor();
  // A label that scripts can click keeps the button for them.
  await log.evaluate(node=>node.scrollTop=0);
  await page.locator("#latest").waitFor();
  // The pane with the newest output lies over it here, so send the event itself.
  const press=selector=>page.locator(selector).dispatchEvent("mousedown",{button:1,bubbles:true,cancelable:true});
  await press("[data-name=cover]");
  await pause(200);
  assert.ok(await page.locator("#latest").isVisible());
  await press("#log");
  await page.locator("#latest").waitFor({state:"hidden"});
  await log.evaluate(node=>node.scrollTop=0);
  await page.locator("#latest").waitFor();
  await page.locator("#latest").click();
  await page.waitForFunction(()=>{
    const log=document.querySelector("#log");
    return document.querySelector("#latest").hidden && log.scrollHeight-log.scrollTop-log.clientHeight<=5;
  });
  socket.write(Buffer.from([255,251,1]));
  await page.waitForFunction(()=>document.querySelector("#line").type==="password");
  assert.ok(await page.locator("#scroll-pages").isHidden());
  // Nothing in the pane can be clicked while typing is hidden.
  socket.write("Linked\r\n");
  await seeing("Go east");
  await log.evaluate(node=>node.scrollTop=0);
  await newest("Go east");
  assert.equal(await tail.locator("button:enabled").count(),0);
  // Nor once the client itself is gone and can no longer say so.
  socket.write(Buffer.from([255,252,1]));
  await tail.locator("button:enabled").first().waitFor();
  child.kill();
  await tail.locator("button:enabled").first().waitFor({state:"detached"});
  assert.deepEqual(errors,[]);
  console.log("Main and mini console scrollback, timestamps and resuming live output passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
