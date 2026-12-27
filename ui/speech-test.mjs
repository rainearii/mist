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
  const script = path.join(home, "actions.lua");
  fs.writeFileSync(script,`
    registerAnonymousEventHandler("ttsSpeechStarted",function(_,line)
      send("speaking "..line,false)
    end)
    registerAnonymousEventHandler("ttsSpeechError",function() send("error",false) end)
    local function waitForVoice()
      if #ttsGetVoices()==0 then tempTimer(0.05,waitForVoice) else send("ready",false) end
    end
    tempTimer(0.05,waitForVoice)
    tempExactMatchTrigger("say",function()
      assert(ttsGetVoices()[1]=="Local" and #ttsGetVoices()==1)
      assert(ttsSetVoiceByName("Local"))
      ttsSetRate(1)
      ttsSetPitch(-0.25)
      ttsSetVolume(0.75)
      ttsSpeak("hello")
      ttsQueue("world")
    end)
    tempExactMatchTrigger("fail",function() ttsSpeak("unavailable") end)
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
  await page.addInitScript(()=>{
    let voices=[{name:"Remote",localService:false},{name:"Local",localService:true}];
    const backend=new EventTarget();
    backend.getVoices=()=>voices;
    backend.speak=line=>{ window.last=line; line.onstart(); };
    backend.cancel=()=>{};
    window.disableVoices=()=>{voices=[];backend.dispatchEvent(new Event("voiceschanged"));};
    Object.defineProperty(window,"speechSynthesis",{value:backend});
    Object.defineProperty(window,"SpeechSynthesisUtterance",{value:class {constructor(text){this.text=text;}}});
  });
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  await until(()=>received.includes("ready"));
  socket.write("say\n");
  await until(()=>received.includes("speaking hello"));
  assert.deepEqual(await page.evaluate(()=>[last.voice.name,last.text,last.volume,last.pitch,last.rate]),["Local","hello",0.75,0.75,2]);
  const caption = page.locator("#speech-caption");
  assert.ok(await caption.isHidden());
  await page.click("#options-menu summary");
  await page.click("#display-open");
  await page.click("#pref-access");
  await page.check('[name=speechCaptions]');
  await page.selectOption('[name=reviewKey]',"ctrlf7");
  await page.click("#display-save");
  await page.waitForSelector("#display",{state:"hidden",timeout:8000});
  await caption.waitFor();
  assert.equal(await caption.textContent(),"hello");
  const settings = JSON.parse(fs.readFileSync(path.join(home,"display.json"),"utf8"));
  assert.equal(settings.interface.speechCaptions,true);
  assert.equal(settings.interface.reviewKey,"ctrlf7");
  await page.evaluate(()=>last.onend());
  await until(()=>received.includes("speaking world"));
  assert.equal(await caption.textContent(),"world");
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#line[type=password]");
  assert.equal(await caption.textContent(),"");
  assert.ok(await caption.isHidden());
  socket.write(Buffer.from([255,252,1]));
  await page.waitForSelector("#line[type=text]");
  assert.ok(await caption.isHidden());
  await page.evaluate(()=>{last.onend();disableVoices();});
  socket.write("fail\n");
  await until(()=>received.includes("error"));
  assert.deepEqual(errors,[]);
  console.log("Local voice selection, speech controls, queue and unavailable backend checks passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
