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
  const script = path.join(home, "format.lua");
  fs.writeFileSync(script,`
    local label=Geyser.Label:new{name="caption",x=10,y=10,width=220,height=50}
    label:echo("Example")
    assert(createMiniConsole("clusters",250,10,180,110))
    showWindow("clusters")
    assert(setWindowWrap("clusters",2))
    echo("clusters","👩‍🚀🇨🇦éX")
    assert(setFont("caption","serif"))
    assert(getFont("caption")=="serif")
    assert(setFont("monospace"))
    assert(setBorderSizes(60,0,0,0))
    assert(setBorderColor(32,48,64))
    assert(setTextFormat("main",1,2,3,120,130,140,true,false,true))
    echo("Formatted\\n")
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
  const page=await browser.newPage({colorScheme:"dark",viewport:{width:1180,height:760}});
  const errors=[];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.locator("[data-name=caption]").waitFor();
  const family=await page.locator("[data-name=caption]").evaluate(node=>getComputedStyle(node).fontFamily);
  assert.equal(family,"serif");
  const shadow=await page.locator("#scroll-area").evaluate(node=>getComputedStyle(node).boxShadow);
  assert.match(shadow,/rgb\(32, 48, 64\)/);
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Formatted"));
  socket.write("\x1b[0mPlain\r\n\x1b[91mBright\r\n\x1b[40mBlack background\r\n\x1b[0mPlain again\r\n");
  const span = text => page.locator("#log").getByText(text,{exact:true}).first();
  const colors = locator => locator.evaluate(el=>{
    const style=getComputedStyle(el);
    return [style.color,style.backgroundColor];
  });
  const log=page.locator("#log");
  await span("Plain again").waitFor();
  const initial = await colors(span("Plain"));
  assert.equal(initial[0],"rgb(220, 231, 233)");
  assert.equal((await colors(log))[1],"rgb(0, 0, 0)");
  const bright = await colors(span("Bright"));
  const formatted = await colors(span("Formatted"));
  assert.equal(bright[0],"rgb(255, 0, 0)");
  assert.deepEqual(formatted,["rgb(120, 130, 140)","rgb(1, 2, 3)"]);
  // Capture clipboard writes without accessing the machine clipboard.
  await page.evaluate(()=>{
    Object.defineProperty(navigator,"clipboard",{configurable:true,value:{
      writeText:async text=>{window.copiedSource=text;},
      write:async ([item])=>{
        const read=async type=>(await item.getType(type)).text();
        window.copiedRich=[await read("text/plain"),await read("text/html")];
      }
    }});
  });
  socket.write("\x1b[0;1mSkip <tag>&\r\n\x1b[1;4;91mBright End\x1b[0m\r\n");
  await span("Bright End").waitFor();
  async function copySelection(action) {
    await page.evaluate(()=>{
      const cells=[...document.querySelectorAll("#log span")];
      const first=cells.find(s=>s.textContent==="Skip <tag>&");
      const last=cells.find(s=>s.textContent==="Bright End");
      first.dataset.action="never-export-this";
      first.title="never-export-this";
      const range=document.createRange();
      range.setStart(first.firstChild,5);
      range.setEnd(last.firstChild,6);
      getSelection().removeAllRanges();
      getSelection().addRange(range);
      first.dispatchEvent(new MouseEvent("contextmenu",{bubbles:true,cancelable:true}));
    });
    await page.getByRole("menuitem",{name:action,exact:true}).click();
  }
  await copySelection("Copy as HTML");
  const source=await page.evaluate(()=>window.copiedSource);
  assert.match(source,/&lt;tag&gt;&amp;/);
  assert.match(source,/rgb\(255, 0, 0\)/);
  assert.match(source,/font-weight: bold/);
  assert.match(source,/underline/);
  assert.doesNotMatch(source,/never-export-this|Skip|End|data-row|<tag>/);
  await copySelection("Copy with formatting");
  await page.waitForFunction(()=>!!window.copiedRich);
  assert.deepEqual(await page.evaluate(()=>window.copiedRich),["<tag>&\nBright",source]);
  await copySelection("Copy");
  assert.equal(await page.evaluate(()=>window.copiedSource),"<tag>&\nBright");
  await page.evaluate(()=>getSelection().removeAllRanges());
  async function appearance(reset=false) {
    await page.locator("#line").press("Alt+p");
    await page.click("#pref-appearance");
    if (reset) await page.click("#reset-colors");
    else for (const [key,color] of [["foreground","#abc123"],["background","#112233"]]) {
      await page.locator('#display input[type=color][name='+key+']').evaluate((input,value)=>{
        input.value=value;
        input.dispatchEvent(new Event("input",{bubbles:true}));
        input.dispatchEvent(new Event("change",{bubbles:true}));
      },color);
    }
    await page.click("#display-apply");
    await page.waitForSelector("#display",{state:"hidden"});
    await page.waitForFunction(bg=>getComputedStyle(document.querySelector("#log")).backgroundColor===bg,
      reset ? "rgb(0, 0, 0)" : "rgb(17, 34, 51)");
  }
  await appearance();
  assert.equal((await colors(span("Plain")))[0],"rgb(171, 193, 35)");
  assert.equal((await colors(span("Plain again")))[0],"rgb(171, 193, 35)");
  assert.deepEqual(await colors(span("Formatted")),formatted);
  assert.equal((await colors(span("Bright")))[0],bright[0]);
  assert.equal((await colors(span("Black background")))[1],"rgb(0, 0, 0)");
  await appearance(true);
  assert.equal((await colors(span("Plain")))[0],initial[0]);
  await page.locator("#line").press("Alt+p");
  await page.click("#pref-appearance");
  assert.equal(await page.locator("#ansi-colors input").count(),16);
  for (const [i,color] of [[9,"#ffbb44"],[0,"#121314"]]) {
    await page.locator("#ansi-"+i).evaluate((input,value)=>{
      input.value=value;
      input.dispatchEvent(new Event("input",{bubbles:true}));
    },color);
  }
  assert.equal((await colors(page.locator("#ansi-colors label").nth(9).locator("span")))[0],"rgb(255, 187, 68)");
  assert.deepEqual(await colors(span("Bright")),bright);
  await page.click("#display-save");
  await page.waitForSelector("#display",{state:"hidden"});
  await page.waitForFunction(()=>current.display.interface.ansi[9]==="#ffbb44");
  assert.equal(JSON.parse(fs.readFileSync(path.join(home,"display.json"))).interface.ansi[9],"#ffbb44");
  assert.equal((await colors(span("Bright")))[0],"rgb(255, 187, 68)");
  assert.equal((await colors(span("Black background")))[1],"rgb(18, 19, 20)");
  assert.deepEqual(await colors(span("Formatted")),formatted);
  assert.deepEqual(await colors(span("Plain")),initial);
  assert.equal((await colors(log))[1],"rgb(0, 0, 0)");
  await page.locator("#line").press("Alt+p");
  await page.click("#pref-appearance");
  await page.click("#reset-ansi");
  await page.click("#display-apply");
  await page.waitForFunction(()=>!current.display.interface.ansi.some(Boolean));
  assert.deepEqual(await colors(span("Bright")),bright);
  assert.equal((await colors(span("Black background")))[1],"rgb(0, 0, 0)");
  const mini=page.locator("[data-name=clusters]");
  for (const text of ["👩‍🚀","🇨🇦","éX"]) {
    await mini.getByText(text,{exact:true}).first().waitFor();
  }
  assert.deepEqual(errors,[]);
  console.log("Console colors, explicit ANSI backgrounds, console font, label font, coloured border and grapheme-safe formatted output passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
