// A script that ignores the stop: the bar says so, and only then does another
// Emergency stop end M*st. SHOTS saves a picture.
import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-stuck-end-"));
const server = net.createServer();
let child, socket;
try {
  const script = path.join(home,"character.lua");
  // Lua runs no hook in the handler of a stop's own error.
  fs.writeFileSync(script,`
    permAlias("Jam", "", "^jam$", "local function spin() while true do end end xpcall(spin, spin)")
  `);
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const peer = once(server,"connection");
  let diagnostics = "";
  child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home,"--script",script],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",bytes=>diagnostics+=bytes);
  const exit = once(child,"exit");
  for (let i=0; i<200 && !/Console: \S+#[0-9a-f]{64}/.test(diagnostics); i++) await pause(50);
  [socket] = await peer;
  socket.on("error",()=>{});
  socket.resume();
  const page = await browser.newPage({viewport:{width:1180,height:760},colorScheme:"dark"});
  page.setDefaultTimeout(10000);
  const errors = [], sent = [];
  page.on("pageerror",error=>errors.push(error));
  page.on("request",request=>{
    if (request.url().endsWith("/input")) sent.push(request.postDataJSON().type);
  });
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const field = page.locator("#line:enabled"), text = page.locator("#stuck-text"), emergency = page.locator("#stuck-emergency");
  await field.fill("jam");
  await field.press("Enter");
  await text.filter({hasText:"Scripts are busy: Alias “Jam”."}).waitFor();
  assert.ok(!(await text.textContent()).includes("does not stop"),"nobody has tried yet");

  // However often it is pressed before the bar says what it does now.
  for (let i=0; i<4; i++) { await emergency.click(); await pause(150); }
  await text.filter({hasText:"The script does not stop. Emergency stop now ends M*st for this game. You lose what was not saved since the last autosave."}).waitFor();
  assert.ok(await page.isHidden("#stuck-stop"));
  if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"stuck-endless-dark.png")});
  await emergency.click();
  await pause(600);
  assert.ok(!sent.includes("endmist"),"a click that came before the words could be read");
  assert.equal(child.exitCode,null);

  // It names a call that is over: an ordinary stop, and nothing ends.
  await pause(600);
  await page.route("**/input",route=>{
    const body = route.request().postDataJSON();
    return body.type==="endmist" ? route.continue({postData:JSON.stringify({...body,call:body.call+2})}) : route.continue();
  });
  sent.length = 0;
  await emergency.click();
  await pause(600);
  assert.deepEqual(sent.filter(type=>["endmist","pauseautomation"].includes(type)),["endmist","pauseautomation"]);
  assert.equal(child.exitCode,null);
  await page.unroute("**/input");

  await emergency.click();
  assert.deepEqual(await exit,[0,null]);
  await page.locator("#status",{hasText:"Disconnected"}).waitFor();
  assert.ok(await page.isHidden("#stuck-bar"));
  assert.ok(await page.isDisabled("#quit"));
  assert.match(diagnostics,/could not be stopped/);
  assert.deepEqual(errors,[]);
  console.log("A script that does not stop is named, and a second stop ends M*st");
} finally {
  await browser.close();
  socket?.destroy();
  if (child?.exitCode === null) child.kill("SIGKILL");
  server.close();
  fs.rmSync(home,{recursive:true,force:true});
}
