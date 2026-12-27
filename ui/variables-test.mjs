import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";

const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-vars-"));
const script = path.join(home,"vars.lua");
// The kept values are assigned only when nothing was restored.
fs.writeFileSync(script,`
hunter = hunter or {name = "Raven", level = 12, [1] = "sword", ["1"] = "shield", [true] = "yes"}
hunter.self = hunter
target = target or "wolf"
gold = 250
awake = true
ran = "no"
markup = "<img src=x onerror=window.injected=1>"
greet = function() ran = "yes" end
trap = setmetatable({}, {__index = function() ran = "yes" end, __tostring = function() ran = "yes" return "" end})
long = {} for i = 1, 450 do long[i] = i * 2 end
tempTrigger("A bear arrives", [[target = "bear"]])
remember("gold")
`);
let child, socket, diagnostic = "";
const server = net.createServer(s => { socket = s; s.on("error",()=>{}); s.resume(); });
async function launch() {
  diagnostic = "";
  const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
  child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home,"--script",script],{stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk => diagnostic += chunk);
  for (let i=0; i<400 && !diagnostic.includes("Console: "); i++) await pause(50);
  const page = await browser.newPage({viewport:{width:1100,height:780}});
  page.setDefaultTimeout(7000);
  await page.goto(diagnostic.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  return page;
}
async function quit() {
  const gone = once(child,"exit");
  child.kill("SIGTERM");
  await gone;
}
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  let page = await launch();
  let answer = "accept";
  const asked = [];
  const listen = page => page.on("dialog",box => { asked.push(box.message()); void box[answer](); });
  listen(page);
  const row = (name,level=1) => page.locator(`#variables-tree [aria-level="${level}"]`).filter({has:page.locator(".vars-name").getByText(name,{exact:true})});
  const status = text => page.waitForFunction(text => document.getElementById("variables-status").textContent.includes(text),text);
  const shows = text => page.waitForFunction(text => document.getElementById("variables-heading").textContent === text,text);
  const open = async () => {
    await page.click("#tools-menu summary");
    await page.click("#variables-open");
    await page.waitForSelector("#variables-search:focus");
    await row("target").waitFor();
  };

  // By mouse.
  await open();
  // Mist sets more globals while it loads packages. None of them is the player's.
  assert.deepEqual(await page.locator(".vars-name").allInnerTexts(),
    ["awake","gold","greet","hunter","long","markup","ran","target","trap"]);
  assert.match(await row("target").innerText(),/text\s+wolf/);
  assert.match(await row("gold").innerText(),/number\s+250\s+saved/);
  assert.match(await row("awake").innerText(),/true or false\s+true/);
  assert.match(await row("markup").innerText(),/<img src=x/);
  assert.equal(await page.locator("#variables img").count(),0);
  assert.equal(await page.evaluate(()=>window.injected),undefined);
  await row("hunter").locator(".vars-twist").click();
  await row('"1"',2).waitFor();
  assert.match(await row("1",2).innerText(),/sword/);
  assert.match(await row('"1"',2).innerText(),/shield/);
  assert.match(await row('"self"',2).innerText(),/contains itself/);
  assert.equal(await row('"self"',2).getAttribute("aria-expanded"),null);

  await row('"level"',2).click();
  await shows('hunter › "level"');
  assert.ok(await page.isHidden("#variables-marks"),"only a whole variable can be saved");
  await page.fill("#variables-value","13");
  await page.click("#variables-apply");
  await status("Changed.");
  assert.match(await row('"level"',2).innerText(),/number\s+13/);
  await page.selectOption("#variables-type","string");
  await page.fill("#variables-value",'") os.exit() --');
  await page.click("#variables-apply");
  await page.waitForFunction(()=>[...document.querySelectorAll(".vars-row")].some(row=>row.textContent.includes("os.exit() --") && row.textContent.includes("text")));

  await row("hunter").click();
  await shows("hunter");
  await page.click("#variables-entry");
  await page.waitForSelector("#variables-name:focus");
  await page.fill("#variables-name","2");
  await page.selectOption("#variables-key","n");
  await page.fill("#variables-value","bow");
  await page.click("#variables-apply");
  await status("Added.");
  assert.match(await row("2",2).innerText(),/bow/);
  await page.fill("#variables-name","name");
  await page.selectOption("#variables-key","s");
  await page.click("#variables-apply");
  await status("already in use");
  await shows("hunter › 2");
  answer = "dismiss";
  await page.click("#variables-delete");
  assert.match(asked.pop(),/Delete “hunter › 2”/);
  await row("2",2).waitFor();
  answer = "accept";
  await page.click("#variables-delete");
  await status("Deleted.");
  assert.equal(await row("2",2).count(),0);

  await row("hunter").click();
  await shows("hunter");
  await page.check("#variables-save");
  await status("saved with the profile");
  await row("target").click();
  await shows("target");
  await page.check("#variables-save");
  await status("saved with the profile");
  if (process.env.SHOTS) {
    await row("hunter").click();
    await shows("hunter");
    await page.screenshot({path:path.join(process.env.SHOTS,"variables.png")});
    await row("target").click();
    await shows("target");
  }

  // A script changes the value while the form is open.
  await page.fill("#variables-value","fox");
  socket.write("A bear arrives\r\n");
  await page.waitForFunction(()=>current.lines.some(row=>row.some(span=>span.text.includes("A bear"))));
  await page.click("#variables-apply");
  await status("changed since it was shown");
  assert.equal(await page.inputValue("#variables-value"),"bear");
  assert.match(await row("target").innerText(),/bear/);

  // Hidden, built-in and read-only ones.
  await row("awake").click();
  await shows("awake");
  await page.check("#variables-hide");
  await status("Hidden.");
  assert.equal(await row("awake").count(),0);
  await page.check("#variables-hidden");
  await row("awake").waitFor();
  await page.uncheck("#variables-hidden");
  await row("greet").click();
  await shows("greet");
  assert.ok(await page.isDisabled("#variables-delete"));
  assert.ok(await page.isDisabled("#variables-apply"));
  await page.check("#variables-builtin");
  await page.fill("#variables-search","string");
  await row("string").click();
  await shows("string");
  assert.match(await page.innerText("#variables-note"),/read-only/);
  assert.ok(await page.isDisabled("#variables-delete"));
  await page.uncheck("#variables-builtin");
  await row("string").waitFor({state:"detached"});
  await page.fill("#variables-search","");

  // More entries on demand.
  await row("long").locator(".vars-twist").click();
  await row("200",2).waitFor();
  assert.equal(await row("201",2).count(),0);
  await page.getByText("Show more (250 left)").click();
  await row("400",2).waitFor();
  await row("long").locator(".vars-twist").click();
  await row("trap").click();
  await shows("trap");
  await page.click("#variables-close");

  // By keyboard, starting from the action search.
  await page.waitForSelector("#line:focus");
  await page.keyboard.press("Control+k");
  await page.keyboard.type("Variables");
  await page.keyboard.press("Enter");
  await page.waitForSelector("#variables-search:focus");
  await row("target").waitFor();
  assert.equal(await row("awake").count(),0);
  await page.keyboard.type("lev");
  await row('hunter › "level"').waitFor();
  assert.equal(await page.locator(".vars-row").count(),1);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await shows('hunter › "level"');
  await page.keyboard.press("Shift+Tab");
  await page.focus("#variables-search");
  await page.keyboard.press("Escape");
  await row("target").waitFor();
  assert.ok(await page.isVisible("#variables"),"Escape clears the search first");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Home");
  const at = name => page.waitForFunction(name => document.activeElement?.querySelector?.(".vars-name")?.textContent === name,name);
  await at("gold");
  await page.keyboard.press("ArrowDown");
  await at("greet");
  await page.keyboard.press("ArrowDown");
  await at("hunter");
  await page.keyboard.press("ArrowRight");
  await row('"name"',2).waitFor();
  await at("hunter");
  await page.keyboard.press("ArrowRight");
  await at("1");
  await page.keyboard.press("ArrowLeft");
  await at("hunter");
  await page.keyboard.press("ArrowLeft");
  await row('"name"',2).waitFor({state:"detached"});
  await page.keyboard.press("End");
  await at("trap");
  await page.keyboard.press("ArrowUp");
  await at("target");
  await page.keyboard.press("Enter");
  await shows("target");
  await at("target");
  for (let i=0; i<20 && await page.evaluate(()=>document.activeElement.id !== "variables-value"); i++) await page.keyboard.press("Tab");
  await page.keyboard.press("Control+a");
  await page.keyboard.type("owl");
  await page.keyboard.press("Tab");
  await page.waitForSelector("#variables-apply:focus");
  await page.keyboard.press("Enter");
  await status("Changed.");
  assert.match(await row("target").innerText(),/owl/);
  assert.ok(await page.evaluate(()=>document.getElementById("variables").contains(document.activeElement)));
  await page.keyboard.press("Escape");
  await page.waitForSelector("#line:focus");
  await open();
  await row("ran").waitFor();
  assert.match(await row("ran").innerText(),/no/,"looking at values must not run script code");

  // A password prompt closes the window and removes what it showed.
  await row("target").click();
  await shows("target");
  // One answer is still on its way when the prompt opens.
  let release, held;
  const gate = new Promise(resolve => { release = resolve; }), waiting = new Promise(resolve => { held = resolve; });
  await page.route("**/variables",async route => {
    const response = await route.fetch();
    held();
    await gate;
    await route.fulfill({response});
  });
  await page.click("#variables-refresh");
  await waiting;
  socket.write(Buffer.from([255,251,1]));
  await page.waitForFunction(()=>current.secret);
  await page.waitForFunction(()=>!document.getElementById("variables").open);
  const late = page.waitForResponse("**/variables");
  release();
  await (await late).finished();
  await page.unroute("**/variables");
  await page.evaluate(()=>new Promise(resolve=>setTimeout(resolve,100)));
  assert.equal(await page.locator(".vars-row").count(),0);
  assert.equal(await page.inputValue("#variables-value"),"");
  assert.equal(await page.inputValue("#variables-name"),"");
  assert.ok(await page.isDisabled("#variables-open"));
  const refused = await page.evaluate(async () => {
    const reply = await fetch("/variables",{method:"POST",headers:{...auth,"Content-Type":"application/json"},
      body:JSON.stringify({generation:current.profileGeneration,action:{read:{path:[{s:"target"}]}}})});
    return [reply.status,await reply.text()];
  });
  assert.equal(refused[0],409);
  assert.doesNotMatch(refused[1],/owl/);
  socket.write(Buffer.from([255,252,1]));
  await page.waitForSelector("#variables-open:enabled",{state:"attached"});

  // Saved and hidden variables are still so after a restart.
  await quit();
  page = await launch();
  listen(page);
  await open();
  assert.match(await row("target").innerText(),/owl\s+saved/);
  assert.equal(await row("awake").count(),0);
  await row("hunter").locator(".vars-twist").click();
  await row('"level"',2).waitFor();
  assert.match(await row('"level"',2).innerText(),/text\s+"\) os.exit\(\) --/);
  assert.match(await row("1",2).innerText(),/sword/);
  assert.match(await row('"1"',2).innerText(),/shield/);
  assert.match(await row("true",2).innerText(),/yes/);
  assert.match(await row('"self"',2).innerText(),/contains itself/);
  console.log("variables: ok");
} finally {
  await browser.close();
  child?.kill();
  server.close();
  socket?.destroy();
}
