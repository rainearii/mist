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
  let socket, diagnostics="", received="";
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => received += bytes.toString());
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  child = spawn(binary, ["127.0.0.1",String(server.address().port),"--web","--home",home],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
  const page=await browser.newPage({viewport:{width:1180,height:760}});
  const errors=[];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const field=page.locator("#line");
  const review=page.locator("#mxp-review");
  const clicks=[];
  page.on("request", request => {
    if (new URL(request.url()).pathname !== "/input") return;
    const input=request.postDataJSON();
    if (input.type === "linkclick") clicks.push(input.id);
  });
  const osc=(target, config, label) =>
    `\x1b]8;;${target}?config=${JSON.stringify(config)}\x1b\\${label}\x1b]8;;\x07`;
  socket.write([
    osc("send:north", {style:{color:"red",hover:{underline:"wavy"},visited:{color:"#123456"}},tooltip:"Go"}, "North"),
    osc("https://game.example/hidden", {spoiler:true}, "Secret"),
    "Discard row "+osc("send:south", {visibility:{action:"conceal",wholeline:true}}, "South"),
    "Keep row\n"
  ].join("\n"));
  const log=page.locator("#log");
  const north=log.getByText("North",{exact:true});
  await north.waitFor();
  assert.equal(await north.evaluate(el=>getComputedStyle(el).color),"rgb(255, 0, 0)");
  assert.equal(await north.getAttribute("title"),"Go\nReview game commands");
  await north.hover();
  assert.equal(await north.evaluate(el=>getComputedStyle(el).textDecorationStyle),"wavy");
  await north.click();
  await review.waitFor();
  assert.deepEqual(clicks,[]);
  await review.getByRole("button",{name:"north",exact:true}).click();
  assert.equal(await field.inputValue(),"north");
  await page.mouse.move(0,0);
  await page.waitForFunction(()=>[...document.querySelectorAll("#log button")].some(el=>
    el.textContent==="North" && getComputedStyle(el).color==="rgb(18, 52, 86)"));
  assert.equal(await log.getByText("Secret").count(),0);
  await log.locator(".link-spoiler").click();
  await log.locator(".game-url").filter({hasText:"Secret"}).waitFor();
  await log.getByText("South",{exact:true}).click();
  await review.getByRole("button",{name:"south",exact:true}).click();
  await log.getByText("Discard row").waitFor({state:"detached"});
  await log.getByText("Keep row").waitFor();
  assert.equal(await log.getByText("South").count(),0);
  assert.equal(clicks.length,3);
  assert.equal(new Set(clicks).size,3);
  assert.ok(clicks.every(id=>Number.isInteger(id) && id>0));
  assert.doesNotMatch(received,/north|south/);
  // A menu: the game's title and names, each beside what it really does.
  socket.write(osc("https://game.example/start", {title:{text:"Old gate",style:{color:"#123456",bold:true}},
    menu:[{Open:"send:open gate"},"-",{Guide:"https://game.example/guide"},{Bad:"https://user:pw@game.example/"}]}, "Gate")+"\n");
  const gate=log.getByText("Gate",{exact:true});
  await gate.click();
  const title=review.getByRole("heading",{name:"Old gate"});
  assert.equal(await title.evaluate(el=>getComputedStyle(el).color),"rgb(18, 52, 86)");
  assert.deepEqual(await review.getByRole("button").allInnerTexts(),
    ["https://game.example/start","Open \nopen gate","Guide \nhttps://game.example/guide","Cancel"]);
  // The game's line stays between the two entries it separates.
  assert.deepEqual(await review.locator("button,hr").evaluateAll(all=>all.map(el=>el.localName==="hr" ? "-" : el.textContent)),
    ["https://game.example/start","Open open gate","-","Guide https://game.example/guide","Cancel"]);
  await review.getByRole("button",{name:"Guide https://game.example/guide"}).click();
  await review.waitFor({state:"hidden"});
  assert.equal(await page.locator("#game-url textarea").inputValue(),"https://game.example/guide");
  assert.equal(await field.inputValue(),"south");
  await page.locator("#url-cancel").click();
  await gate.click();
  await review.getByRole("button",{name:"Open open gate"}).click();
  assert.equal(await field.inputValue(),"open gate");
  // Selection: one of a group, and the command names the next state.
  const pick=(value,label)=>osc("send:pick "+value, {style:{selected:{color:"#654321"}},selection:{group:"g",value}}, label);
  socket.write(pick("a","Alpha")+" "+pick("b","Beta")+"\n");
  const alpha=log.getByText("Alpha",{exact:true}), beta=log.getByText("Beta",{exact:true});
  const pressed=async(a,b)=>page.waitForFunction(([a,b])=>["Alpha","Beta"].every((text,i)=>
    [...document.querySelectorAll("#log button")].some(el=>el.textContent===text && el.ariaPressed===String([a,b][i]))),[a,b]);
  await pressed(false,false);
  await alpha.click();
  await review.getByRole("button",{name:"pick a?selected=true",exact:true}).click();
  await pressed(true,false);
  await page.mouse.move(0,0);
  assert.equal(await alpha.evaluate(el=>getComputedStyle(el).color),"rgb(101, 67, 33)");
  await beta.click();
  await review.getByRole("button",{name:"pick b?selected=true",exact:true}).click();
  await pressed(false,true);
  await beta.click();
  await review.getByRole("button",{name:"pick b?selected=false",exact:true}).click();
  assert.equal(await field.inputValue(),"pick b?selected=false");
  await pressed(false,false);
  assert.doesNotMatch(received,/open gate|pick/);
  await field.fill("");
  const link=log.locator(".mxp-suggestion").filter({hasText:"Treasure"});
  socket.write(Buffer.from([255,251,91]));
  socket.write("\x1b[1z<SEND href='Inspect Key|take key'>Treasure</SEND>\n");
  await link.waitFor();
  await field.fill("keep draft");
  await link.click();
  assert.equal(await review.locator("button:focus").textContent(),"Cancel");
  await page.keyboard.press("Escape");
  assert.equal(await field.inputValue(),"keep draft");
  await link.click();
  await review.getByText("Inspect Key",{exact:true}).click();
  assert.equal(await field.inputValue(),"Inspect Key");
  await pause(200);
  assert.ok(!received.includes("Inspect Key") && !received.includes("take key"));
  await field.press("Enter");
  await until(()=>received.includes("Inspect Key"));
  socket.write("\x1b[6z<!EL loot '<C &ink;><SEND HREF=\"Take &id;\">' ATT='id ink'><loot Gem #123456>Ruby</loot>\n\x1b[0z");
  const ruby=log.getByText("Ruby",{exact:true});
  assert.equal(await ruby.evaluate(el=>getComputedStyle(el).color),"rgb(18, 52, 86)");
  await ruby.click();
  await review.getByRole("button",{name:"Take Gem",exact:true}).click();
  assert.equal(await field.inputValue(),"Take Gem");
  assert.ok(!received.includes("Take Gem"));
  await page.evaluate(()=>{window.opened=[];window.open=(...args)=>window.opened.push(args);});
  socket.write("\x1b[1z<A HREF='https://game.example/Sea?a=1&amp;b=2'>Map</A> <A href='javascript:alert(1)'>No</A>\n");
  const site=log.locator(".game-url").filter({hasText:"Map"});
  await site.click();
  assert.equal(await site.innerText(),"Map");
  assert.equal(await page.locator("#game-url textarea").inputValue(),"https://game.example/Sea?a=1&b=2");
  assert.deepEqual(await page.evaluate(()=>window.opened),[]);
  await page.locator("#url-open").evaluate(button=>button.click());
  assert.deepEqual(await page.evaluate(()=>window.opened),[]);
  await page.locator("#url-open").click();
  assert.deepEqual(await page.evaluate(()=>window.opened),[["https://game.example/Sea?a=1&b=2","_blank","noopener,noreferrer"]]);
  await page.locator("#url-cancel").click();
  await site.click();
  socket.write(Buffer.from([255,251,1]));
  await page.locator("#game-url").waitFor({state:"hidden"});
  await page.waitForSelector("#line[type=password]");
  assert.equal(await site.count(),0);
  socket.write(Buffer.from([255,252,1]));
  await page.waitForSelector("#line[type=text]");
  await link.click();
  socket.write(Buffer.from([255,251,1]));
  await review.waitFor({state:"hidden"});
  assert.equal(await field.inputValue(),"");
  assert.deepEqual(errors,[]);
  console.log("OSC 8 looks, menus, selection, link clicks, MXP review, cancel, editable command, explicit submit and hidden input passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
