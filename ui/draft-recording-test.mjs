// The trigger editor tries a draft trigger on one of the player's recordings.
// SHOTS=folder keeps a screenshot.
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

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-draft-recording-"));
const game = net.createServer();
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
let child, socket, diagnostic = "", received = "";
const errors = [];
async function until(check,message) {
  for (let i=0;i<200;i++) {
    if (await check()) return;
    await pause(50);
  }
  throw Error(message);
}
// The packets of a recording: a delay, a length and the bytes.
function recording(name,...packets) {
  fs.writeFileSync(path.join(home,name),Buffer.concat(packets.flatMap(text => {
    const head = Buffer.alloc(8), bytes = Buffer.from(text);
    head.writeInt32BE(1000,0);
    head.writeUInt32BE(bytes.length,4);
    return [head,bytes];
  })));
}
try {
  recording("replay-1600000000-00112233445566ff.dat","A rat hits you for 5.\r\n".repeat(130));
  // Without the cancel, this takes longer than the wait for the next test.
  recording("replay-1500000000-00112233445566ff.dat",...Array(150).fill("The sea is calm.\r\n".repeat(20000)));
  fs.writeFileSync(path.join(home,"private.dat"),"no recording");
  game.listen(0,"127.0.0.1");
  await once(game,"listening");
  const peer = once(game,"connection");
  const env = {...process.env,HOME:home,MIST_SSH_CONFIG_DIR:path.join(home,"config")};
  for (const k of Object.keys(env)) if (k.startsWith("MUD_MCP_")) delete env[k];
  child = spawn(binary,["127.0.0.1",String(game.address().port),"--web","--no-browser","--home",home],
    {env,stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk=>diagnostic+=chunk);
  await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostic),"No console");
  [socket] = await peer;
  socket.on("error",()=>{});
  socket.on("data",chunk=>received+=chunk.toString("latin1"));
  const page = await browser.newPage({viewport:{width:1100,height:800},colorScheme:"dark"});
  page.setDefaultTimeout(8000);
  page.on("pageerror",error=>errors.push(error));
  await page.goto(diagnostic.match(/Console: (\S+)/)[1]);
  await page.locator("#line:enabled").waitFor();

  // The newest recording is made here, by the player.
  await page.click("#foot-replay");
  await page.waitForFunction(()=>current.recording.active);
  socket.write("A quiet room.\r\nA wolf <img src=x onerror=boom()> hits you for 12.\r\nYou hit a wolf for 30.\r\n");
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("for 30."));
  await page.click("#foot-replay");
  await page.waitForFunction(()=>!current.recording.active);

  await page.click("#tools-menu summary");
  await page.click("#automation-triggers");
  await page.click("#ae-add");
  const editor = page.locator("#automation-editor");
  const label = name => editor.getByLabel(name,{exact:true});
  await label("Match 1").selectOption("regex");
  await label("Pattern 1").fill("(?<who>\\w+) .*hits you for (\\d+)");
  // Its actions would show in the game or in what the game receives.
  await label("Lua source").fill('send("ran-draft", false) echo("ran-draft")');
  const panel = page.locator("#ae-recording-test");
  const status = panel.getByRole("status"), rows = panel.locator("tbody tr");
  const choose = panel.getByLabel("Recording",{exact:true});
  const test = panel.getByRole("button",{name:"Test on recording"});
  const cancel = panel.getByRole("button",{name:"Cancel test"});
  const bodies = [];
  page.on("request",request => {
    if (request.url().endsWith("/automation")) bodies.push(request.postDataJSON());
  });
  await panel.locator("summary").focus();
  await page.keyboard.press("Enter");
  await until(async ()=>await choose.locator("option").count() === 3,"The recordings were not listed");
  const names = await choose.locator("option").evaluateAll(all=>all.map(option=>option.value));
  assert.equal(names[1],"replay-1600000000-00112233445566ff.dat");
  await test.click();
  await until(async ()=>(await status.textContent()) === "1 match.","No result: "+await status.textContent());
  assert.deepEqual(Object.keys(bodies.findLast(body => "recording" in body) ?? {}).sort(),["generation","recording"]);
  assert.ok(!JSON.stringify(bodies).includes("ran-draft"),"The draft's script was sent");
  assert.equal(await rows.count(),1);
  assert.equal(await rows.locator("td").nth(1).textContent(),"A wolf <img src=x onerror=boom()> hits you for 12.");
  assert.equal(await panel.locator("img").count(),0,"Recorded text became a picture");
  assert.match(await rows.locator("td").nth(2).textContent(),/matches\[2\] · who = "A"matches\[3\] = "12"/);
  assert.equal(await test.evaluate(node=>node===document.activeElement),true,"Focus was lost");
  if (process.env.SHOTS) {
    fs.mkdirSync(process.env.SHOTS,{recursive:true});
    await panel.scrollIntoViewIfNeeded();
    await page.screenshot({path:path.join(process.env.SHOTS,"test-on-recording.png")});
  }

  // An edit makes the result out of date.
  await label("Pattern 1").fill("rat hits");
  assert.equal(await status.textContent(),"");
  assert.equal(await rows.count(),0);
  await choose.selectOption(names[1]);
  await test.click();
  await until(async ()=>/^130 matches\. Showing the first 100\./.test(await status.textContent()),"No limited result");
  assert.equal(await rows.count(),100);

  // A long test can be cancelled, and the next one can start.
  await choose.selectOption(names[2]);
  await test.click();
  assert.equal(await cancel.evaluate(node=>node===document.activeElement),true);
  // The game goes on during the test.
  socket.write("Still playing.\r\n");
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Still playing."));
  assert.equal(await status.textContent(),"Testing…");
  await cancel.click();
  // Its late reply must not change this.
  await pause(300);
  assert.equal(await status.textContent(),"Test cancelled.");
  assert.ok(await cancel.isHidden());
  await choose.selectOption(names[1]);
  await until(async ()=>{
    await test.click();
    await until(async ()=>(await status.textContent()) !== "Testing…","The test did not end");
    return /^130 matches/.test(await status.textContent());
  },"A cancelled test kept its place");

  // Closing the panel or a password prompt clears the result.
  socket.write(Buffer.from([255,251,1]));
  await page.waitForFunction(()=>current.secret);
  await until(async ()=>await rows.count() === 0,"A password prompt kept the result");
  socket.write(Buffer.from([255,252,1]));
  await page.waitForFunction(()=>!current.secret);

  // A recording deleted meanwhile is refused.
  fs.rmSync(path.join(home,names[1]));
  await test.click();
  await until(async ()=>/no longer there/.test(await status.textContent()),"A missing recording was not reported");
  for (const name of names.filter(name=>name!==names[1])) fs.rmSync(path.join(home,name));
  await panel.locator("summary").click();
  await panel.locator("summary").click();
  await until(async ()=>/You have no recordings yet/.test(await status.textContent()),"No hint without recordings");
  assert.ok(await test.isDisabled());

  assert.ok(!received.includes("ran-draft"));
  assert.ok(!(await page.locator("#log").textContent()).includes("ran-draft"));
  assert.deepEqual(errors,[]);
  const exited = once(child,"exit");
  await page.close();
  await quit(diagnostic);
  await exited;
  child = undefined;
  console.log("Draft triggers on recordings: OK");
} finally {
  await browser.close();
  socket?.destroy();
  game.close();
  if (child) {
    const exited = once(child,"exit");
    child.kill();
    await exited;
  }
  fs.rmSync(home,{recursive:true,force:true,maxRetries:5,retryDelay:100});
}
