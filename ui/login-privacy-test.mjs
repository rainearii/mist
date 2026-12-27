// Use only an isolated client, fake credentials and a loopback Telnet server.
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

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const canaries = ["PrivateBare", "PrivateEcho", "PrivatePrompt", "PrivateConnect", "PrivateAccount",
  "PrivateAuth", "PrivateToken", "PrivateNested", "PrivateChallenge", "PrivateTicket", "PrivateVerifier",
  "HiddenPhrase", "HiddenPin", "HiddenRecovery"];
function clean(text, source) {
  for (const marker of canaries) assert.ok(!text.includes(marker), marker+" leaked to "+source);
}
async function until(check, message) {
  for (let i=0; i<200; i++) {
    if (check()) return;
    await pause(50);
  }
  throw Error(message);
}

async function run(format) {
  const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-login-"));
  const saved = path.join(home,"commands.json"), replay = path.join(home,"record.dat");
  const server = net.createServer();
  const page = await browser.newPage();
  page.setDefaultTimeout(6000);
  const errors = [];
  page.on("pageerror",e=>errors.push(e));
  let child, socket, diagnostics="", received="";
  try {
    server.listen(0,"127.0.0.1");
    await once(server,"listening");
    const peer = once(server,"connection");
    const env = {...process.env};
    for (const key of Object.keys(env)) if (key.startsWith("MUD_MCP_")) delete env[key];
    child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser",
      "--home",home,"--history",saved,"--log",format,"--record",replay],
      {env,stdio:["ignore","pipe","pipe"]});
    for (const pipe of [child.stderr,child.stdout]) pipe.on("data",chunk=>diagnostics+=chunk);
    await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostics),"No console opened");
    [socket] = await peer;
    socket.on("data",chunk=>received+=chunk.toString("latin1"));
    await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
    const field = page.locator("#line:enabled");
    await field.waitFor();
    await page.evaluate(markers=>{
      window.unsafeOutput = false;
      new MutationObserver(()=>{
        if (markers.some(marker=>document.body.textContent.includes(marker))) window.unsafeOutput = true;
      }).observe(document.body,{childList:true,characterData:true,subtree:true});
    },canaries);
    const submit = async text=>{
      await field.fill(text);
      await field.press("Enter");
      await until(()=>received.includes(text+"\r\n"),"Command did not reach the test MUD");
    };
    const visible = text=>page.waitForFunction(marker=>document.querySelector("#log").textContent.includes(marker), text);
    const telnet = (...bytes)=>socket.write(Buffer.from(bytes));
    const gmcp = message=>{
      telnet(255,250,201);
      socket.write(message);
      telnet(255,240);
    };
    telnet(255,251,201);
    await until(()=>received.includes("\xff\xfd\xc9"),"GMCP not negotiated");
    gmcp('Char.Status {"nested":{"code_verifier":"PrivateVerifier"}}');
    gmcp('Char.Status {"fields":[{"passphrase":"HiddenPhrase","recovery_code":"HiddenRecovery"}]}');
    gmcp('Mist.OIDC.Challenge {"value":"PrivateChallenge"}');
    gmcp('mIst.oiDC.Ticket PrivateTicket');
    gmcp('Char.Login.Default {"user":"PrivateAuth"}');
    gmcp('Char.Vitals {"hp":35,"inner":[{"password":"PrivateNested","access_token":"PrivateToken"}]}');
    socket.write("PublicStart\r\n");
    await visible("PublicStart");
    await submit("look");
    // No ECHO negotiation or prompt terminator before the first password.
    socket.write("Password:");
    await page.waitForSelector("#line[type=password]");
    await submit("PrivateBare");
    socket.write("\r\nPublicWelcome\r\n");
    await visible("PublicWelcome");
    await page.waitForSelector("#line[type=text]");
    await field.press("ArrowUp");
    assert.equal(await field.inputValue(),"look");
    await field.fill("");
    telnet(255,251,1);
    await page.waitForSelector("#line[type=password]");
    await submit("PrivateEcho-123");
    // Reflect only a prefix. Keep the line unfinished across WONT ECHO.
    socket.write("PrivateEcho");
    await pause(240);
    telnet(255,252,1);
    socket.write("\r\nPublicResume\r\n");
    await visible("PublicResume");
    await page.waitForSelector("#line[type=text]");
    socket.write("Account Password: ");
    await page.waitForSelector("#line[type=password]");
    await submit("PrivatePrompt-456");
    socket.write("\r\nPublicLogin\r\n");
    await visible("PublicLogin");
    await page.waitForSelector("#line[type=text]");
    await submit("connect PrivateAccount PrivateConnect");
    await submit("look;@pin HiddenPin");
    await submit("north");
    socket.write("PublicFinish\r\n");
    await visible("PublicFinish");
    await field.press("ArrowUp");
    assert.equal(await field.inputValue(),"north");
    await field.press("ArrowUp");
    assert.equal(await field.inputValue(),"look");
    await field.press("Control+r");
    await page.waitForSelector("#recall-list [role=option]");
    clean(await page.textContent("#recall-list"),"history recall");
    clean(await page.content(),"DOM");
    assert.equal(await page.evaluate(()=>window.unsafeOutput),false,"transient DOM leak");
    assert.deepEqual(errors,[]);
    const exited = once(child,"exit");
    await quit(diagnostics);
    await exited;
    clean(diagnostics,"diagnostics");
    assert.deepEqual(JSON.parse(fs.readFileSync(saved,"utf8")).lines,["look","north"]);
    for (const file of fs.readdirSync(home,{recursive:true})) {
      const target = path.join(home,file);
      if (fs.statSync(target).isFile()) clean(fs.readFileSync(target),file);
    }
    const logs = path.join(home,"logs");
    const transcript = fs.readFileSync(path.join(logs,fs.readdirSync(logs)[0]),"utf8");
    const bytes = fs.readFileSync(replay), packets = [];
    for (let i=0;i<bytes.length;) {
      const size = bytes.readUInt32BE(i+4);
      assert.ok(i+8+size<=bytes.length);
      packets.push(bytes.subarray(i+8,i+8+size));
      i+=8+size;
    }
    const recorded = Buffer.concat(packets);
    clean(recorded,"joined replay packets");
    for (const marker of ["PublicStart","PublicResume","PublicFinish"]) {
      assert.ok(transcript.includes(marker),format+" transcript missing "+marker);
      assert.ok(recorded.includes(marker),"recording missing "+marker);
    }
  } finally {
    socket?.destroy();
    child?.kill();
    server.close();
    await page.close();
    fs.rmSync(home,{recursive:true});
  }
}

try {
  for (const format of ["text","html"]) await run(format);
  console.log("Synthetic login privacy, history, transcripts and replay checks passed");
} finally {
  await browser.close();
}
