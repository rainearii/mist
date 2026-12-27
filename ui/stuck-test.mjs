// The bar that names a stuck script, Stop this script and Turn on again.
// SHOTS saves pictures.
import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";
import { quit } from "./quit.mjs";

async function until(check, message) {
  for (let i=0; i<200; i++) {
    if (await check()) return;
    await pause(50);
  }
  throw Error(message);
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-stuck-"));
const server = net.createServer();
let child, socket;
try {
  const name = "<img src=x onerror=alert(1)> орк " + "x".repeat(200);
  const script = path.join(home,"character.lua");
  fs.writeFileSync(script,`
    hits = 0
    tempTrigger("orc", function() hits = hits + 1 end)
    tempAlias("^hits$", function() send("hits " .. hits, false) end)
    tempAlias("^calm$", function() calm = true end)
    permSubstringTrigger(${JSON.stringify(name)}, "", {"spin"}, "while not calm do end send('calm', false)")
    permAlias("Walker", "", "^walk$", "while true do end")
    registerAnonymousEventHandler("go", function() while true do end end)
    tempAlias("^go$", function() raiseEvent("go") end)
  `);
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const peer = once(server,"connection");
  let diagnostics = "", received = "";
  child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home,"--script",script],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",bytes=>diagnostics+=bytes);
  await until(()=>/Console: \S+#[0-9a-f]{64}/.test(diagnostics),"no console");
  [socket] = await peer;
  socket.on("error",()=>{});
  socket.on("data",bytes=>received+=bytes.toString("latin1"));
  const page = await browser.newPage({viewport:{width:1180,height:760},colorScheme:"dark"});
  page.setDefaultTimeout(10000);
  const errors = [];
  page.on("pageerror",error=>errors.push(error));
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const field = page.locator("#line:enabled"), bar = page.locator("#stuck-bar"), text = page.locator("#stuck-text");
  await field.waitFor();
  const shot = async file => {
    if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,file)});
  };
  const type = async text => { await field.fill(text); await field.press("Enter"); };
  const answered = async (command, answer) => {
    received = "";
    await type(command);
    await until(()=>received.includes(answer+"\r\n"),`${command}: ${JSON.stringify(received)}`);
  };
  const focused = () => page.evaluate(()=>document.activeElement.id);
  assert.ok(await bar.isHidden());

  // An alias first: a short name, for the keyboard and the pictures.
  await type("walk");
  await text.filter({hasText:"Scripts are busy: Alias “Walker”."}).waitFor();
  assert.equal(await text.getAttribute("role"),"alert");
  assert.ok(await page.isVisible("#stuck-emergency"));
  assert.ok(await page.isHidden("#stuck-on"));
  // It is said once, not with every answer of the client.
  await page.evaluate(()=>{
    window.said = 0;
    new MutationObserver(()=>said++).observe(document.getElementById("stuck-text"),{childList:true,characterData:true,subtree:true});
  });
  await pause(1500);
  assert.equal(await page.evaluate(()=>said),0);
  await shot("stuck-busy-dark.png");
  await page.focus("#stuck-stop");
  await page.keyboard.press("Enter");
  await text.filter({hasText:"Stopped: Alias “Walker”. It stays off until you turn it on again or restart M*st."}).waitFor();
  assert.ok(await page.isHidden("#stuck-stop"));
  assert.ok(await page.isHidden("#stuck-emergency"));
  assert.equal(await focused(),"line");
  await shot("stuck-stopped-dark.png");
  // Nothing else is paused, and the alias is off: the game gets the word.
  assert.equal(await page.getAttribute("#foot-stop","aria-pressed"),"false");
  socket.write("An orc arrives\r\n");
  await page.locator("#log",{hasText:"An orc arrives"}).waitFor();
  await answered("hits","hits 1");
  await answered("walk","walk");
  await page.evaluate(()=>document.querySelector("#show-errors").click());
  await page.locator("#error-list",{hasText:"Stopped by Stop this script"}).waitFor();
  await page.keyboard.press("Escape");
  await page.click("#stuck-close");
  await until(()=>bar.isHidden(),"Dismiss leaves the bar");
  assert.equal(await focused(),"line");

  // The name is only text, in one element, and short.
  socket.write("spin\r\n");
  await text.filter({hasText:"Trigger “<img src=x onerror=alert(1)> орк x"}).waitFor();
  assert.equal(await bar.locator("img").count(),0);
  assert.ok((await text.locator("bdi").first().textContent()).length<=81);

  // Lua outside any item has no call to stop. The next answer names the trigger again.
  const loose = await page.evaluate(()=>{
    StuckBar.report(JSON.stringify({call:0,kind:"",name:"",package:"Travel",place:"travel.lua:4"}));
    const shown = id => !document.getElementById(id).hidden;
    return [document.getElementById("stuck-text").textContent,shown("stuck-stop"),shown("stuck-emergency")];
  });
  assert.deepEqual(loose,["Scripts are busy: travel.lua:4 (Package Travel).",false,true]);
  await page.locator("#stuck-stop").waitFor();

  // A click that names another call changes nothing.
  const late = await page.evaluate(async ()=>(await sendNow({type:"stopscript",call:1})).status);
  assert.equal(late,409);
  await pause(300);
  assert.ok(await page.isVisible("#stuck-stop"));
  await page.route("**/input",route=>{
    const body = route.request().postDataJSON();
    if (body.type!=="stopscript") return route.continue();
    return route.continue({postData:JSON.stringify({...body,call:body.call+1})});
  });
  await page.click("#stuck-stop");
  await page.locator("#notice",{hasText:"That script has already ended."}).waitFor();
  await page.unroute("**/input");
  await page.click("#stuck-stop");
  await text.filter({hasText:/^Stopped: Trigger/}).waitFor();

  // On again, by keyboard. It would be stuck again, but it is calm now.
  await answered("hits","hits 1");
  await type("calm");
  received = "";
  socket.write("spin\r\n");
  await answered("hits","hits 1");
  assert.ok(!received.includes("calm"),"it started while it was off");
  await page.focus("#stuck-on");
  await page.keyboard.press("Enter");
  await until(()=>bar.isHidden(),"Turn on again leaves the bar");
  assert.equal(await focused(),"line");
  received = "";
  socket.write("spin\r\n");
  await until(()=>received.includes("calm\r\n"),"it stays off");

  // A handler without a name is no item to switch off, and the bar says so.
  await type("go");
  await text.filter({hasText:/Scripts are busy: Event handler “go”, .*:\d+\./}).waitFor();
  await page.click("#stuck-stop");
  await text.filter({hasText:/^Stopped: Event handler “go”, .*It can start again\.$/}).waitFor();
  assert.ok(await page.isHidden("#stuck-on"));
  await page.click("#stuck-close");
  await until(()=>bar.isHidden(),"Dismiss leaves the handler");

  // Emergency stop is still there, and pauses everything.
  await type("go");
  await page.waitForSelector("#stuck-emergency:visible");
  await page.click("#stuck-emergency");
  await page.waitForSelector("#foot-stop[aria-pressed=true]");
  await until(()=>bar.isHidden(),"Emergency stop leaves the bar");

  // Losing the game does not take the focus from the bar.
  await page.click("#foot-stop");
  await page.waitForSelector("#foot-stop[aria-pressed=false]");
  await type("go");
  await page.click("#stuck-stop");
  await text.filter({hasText:/^Stopped: Event handler/}).waitFor();
  await page.focus("#stuck-close");
  socket.destroy();
  await page.locator("#status",{hasText:"Disconnected"}).waitFor();
  assert.equal(await focused(),"stuck-close");
  assert.deepEqual(errors,[]);
  console.log("Stuck script named, stopped alone, switched off and turned on again");

  const gone = once(child,"exit");
  await quit(diagnostics);
  await gone;
} finally {
  await browser.close();
  socket?.destroy();
  if (child?.exitCode === null) child.kill("SIGKILL");
  server.close();
  fs.rmSync(home,{recursive:true,force:true});
}
