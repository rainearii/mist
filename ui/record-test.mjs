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
// A Windows client reports drive paths to the Linux runner: Z:\ under Wine, others from WSL.
function hostPath(file) {
  if (process.platform === "win32" || !/^[a-z]:[\\/]/i.test(file)) return file;
  const drive=file[0].toLowerCase();
  return (drive === "z" ? "" : "/mnt/"+drive)+file.slice(2).replaceAll("\\","/");
}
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
  page.on("pageerror",error=>errors.push(error));
  page.setDefaultTimeout(8000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const button=page.locator("#record");
  socket.write("Before capture\r\n");
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Before capture"));
  await page.click("#log-menu summary");
  await button.click();
  assert.equal(await page.evaluate(()=>document.activeElement.id),"record-cancel");
  await page.keyboard.press("Escape");
  assert.equal(fs.readdirSync(home).filter(f=>f.endsWith(".dat")).length,0);
  await page.click("#foot-replay");
  await page.waitForFunction(()=>current.recording.active);
  const reported=await page.evaluate(()=>current.recording.path);
  const file=hostPath(reported);
  assert.equal(path.dirname(file),home);
  assert.match(path.basename(file),/^replay-\d+-[a-f0-9]{16}\.dat$/);
  assert.ok((await page.textContent("#notice")).includes(reported));
  const incoming="At sea 🌊\r\n";
  socket.write(incoming);
  await page.waitForFunction(()=>current.recording.bytes>0 && document.querySelector("#log").textContent.includes("At sea"));
  await page.evaluate(()=>post({type:"send",text:"outgoing",secret:false,entry:true}));
  await until(()=>received.includes("outgoing"));
  await page.click("#log-menu summary");
  await button.click();
  await page.getByRole("button",{name:"Stop recording"}).click();
  await page.waitForFunction(()=>!current.recording.active);
  assert.match(await page.textContent("#notice"),/Recording saved/);
  const size=fs.statSync(file).size;
  assert.equal(size,await page.evaluate(()=>current.recording.bytes));
  socket.write("After capture\r\n");
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("After capture"));
  const bytes=fs.readFileSync(file);
  let packets=[];
  for(let i=0;i<bytes.length;) {
    const len=bytes.readUInt32BE(i+4);
    packets.push(bytes.subarray(i+8,i+8+len));
    i+=8+len;
  }
  assert.equal(Buffer.concat(packets).toString(),incoming);
  await page.click("#log-menu summary");
  await button.click();
  await page.click("#record-start");
  await page.waitForFunction(()=>current.recording.active);
  assert.notEqual(await page.evaluate(()=>current.recording.path),reported);
  await page.click("#log-menu summary");
  await button.click();
  await page.selectOption("#transcript-format","html");
  await page.check("#transcript-timestamps");
  await page.click("#transcript-toggle");
  await page.waitForFunction(()=>current.transcript.active);
  const log=await page.evaluate(()=>current.transcript);
  log.path=hostPath(log.path);
  assert.ok(log.html && log.timestamps);
  assert.equal(path.dirname(log.path),path.join(home,"logs"));
  socket.write("Private <chat> & friends\r\n");
  await until(()=>fs.readFileSync(log.path,"utf8").includes("&lt;chat&gt;"));
  await page.click("#log-menu summary");
  await button.click();
  assert.ok(await page.isDisabled("#transcript-format"));
  await page.click("#transcript-toggle");
  await page.waitForFunction(()=>!current.transcript.active);
  assert.ok(await page.evaluate(()=>current.recording.active));
  const html=fs.readFileSync(log.path,"utf8");
  assert.match(html,/\d\d:\d\d:\d\d\.\d{3}/);
  assert.ok(!html.includes("After capture"));
  await page.click("#log-menu summary");
  await button.click();
  await page.selectOption("#transcript-format","text");
  await page.uncheck("#transcript-timestamps");
  await page.click("#transcript-toggle");
  await page.waitForFunction(()=>current.transcript.active);
  const txt=hostPath(await page.evaluate(()=>current.transcript.path));
  assert.match(txt,/\.txt$/);
  await page.evaluate(revision=>post({type:"transcript",generation:current.profileGeneration,revision,
    start:false,html:false,timestamps:false}),log.revision);
  socket.write("Still logging\r\n");
  await until(()=>fs.readFileSync(txt,"utf8")==="Still logging\n");
  assert.equal(fs.readFileSync(log.path,"utf8"),html);
  await page.click("#foot-log");
  await page.waitForFunction(()=>!current.transcript.active);
  await page.click("#foot-replay");
  await page.waitForFunction(()=>!current.recording.active);
  assert.deepEqual(errors,[]);
  console.log("Live replay recording, independent HTML/text transcripts, timestamps and stale stop checks passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
