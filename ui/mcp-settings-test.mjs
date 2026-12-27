// Synthetic game, token and disposable profile. No real assistant or remote connection.
import {chromium} from "playwright-core";
import assert from "node:assert/strict";
import {execFileSync, spawn} from "node:child_process";
import {randomBytes} from "node:crypto";
import {once} from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import {setTimeout as pause} from "node:timers/promises";

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-pair-"));
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
const game = net.createServer(), probe = net.createServer();
const token = randomBytes(32).toString("hex");
let socket, child;
try {
  for (const s of [game,probe]) { s.listen(0,"127.0.0.1"); await once(s,"listening"); }
  const port = probe.address().port;
  await new Promise(resolve=>probe.close(resolve));
  const peer = once(game,"connection");
  const env = Object.fromEntries(Object.entries(process.env).filter(([k])=>!k.startsWith("MUD_MCP_")));
  Object.assign(env,{MUD_MCP_TOKEN:token,MUD_MCP_PROFILE:"Demo",MUD_MCP_PORT:String(port)});
  child = spawn(binary,["127.0.0.1",String(game.address().port),"--web","--no-browser","--profile","Demo","--home",home],
    {env,stdio:["ignore","ignore","pipe"]});
  let log = "";
  child.stderr.on("data",chunk=>log+=chunk);
  for (let i=0;i<300 && !/Console: .*#[0-9a-f]{64}/.test(log);i++) await pause(50);
  assert.ok(!log.includes(token));
  const url = log.match(/Console: (\S+)/)[1];
  const endpoint = new URL("/mcp-settings",url);
  const headers = {"Content-Type":"application/json",Authorization:"Bearer "+new URL(url).hash.slice(1)};
  const post = data=>fetch(endpoint,{method:"POST",headers,body:JSON.stringify({generation:0,...data})});
  [socket] = await peer;
  const page = await browser.newPage({viewport:{width:920,height:700}});
  page.setDefaultTimeout(8000);
  const errors=[];
  page.on("pageerror",e=>errors.push(e));
  await page.goto(url);
  await page.waitForSelector("#line:enabled");
  await page.keyboard.press("Alt+p");
  await page.click("#pref-mcp");
  await page.waitForSelector("#mcp-stop:visible");
  assert.match(await page.textContent("#mcp-state"),new RegExp(port+" .*Read only"));
  assert.ok(await page.isHidden("#mcp-start"));
  assert.ok(!(await page.content()).includes(token));
  assert.equal((await post({generation:1234,settings:{enabled:false}})).status,409);
  assert.equal((await post({settings:{enabled:true,lua:true,port}})).status,409);
  const state = await (await post({})).json();
  assert.equal(state.lua,false);
  assert.ok(!JSON.stringify(state).includes(token));
  await page.click("#mcp-stop");
  await page.waitForFunction(()=>document.querySelector("#mcp-state").textContent==="MCP is off");
  assert.equal((await (await post({})).json()).source,"off");
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#line[type=password]");
  assert.equal((await post({})).status,409);
  socket.write(Buffer.from([255,252,1]));
  await page.waitForSelector("#line[type=text]");
  // The prompts, without creating a real pairing.
  assert.deepEqual(state.command,{program:binary,args:["--mcp-bridge"]});
  const args=["--terminal","--mcp-bridge"];
  const command={program:"/home/robin/it's my \"M*st\" $HOME/mist",args};
  const mist=path=>({program:path+String.raw`\mist.exe`,args});
  const laptop={address:"100.64.0.7",name:"laptop.example.ts.net."};
  const tailnet=(more={})=>({installed:true,running:true,own:"100.64.0.2",list:[laptop,{address:"100.64.0.9",name:null}],...more});
  let last, answer={};
  await page.route("**/mcp-settings",async route=>{
    last=route.request().postDataJSON();
    const s=last.settings;
    await route.fulfill({json:{supported:true,source:!s?.enabled ? "off" : s.peer ? "device" : "local",port:s?.enabled ? port : null,
      peer:s?.peer ?? null,remember:!!s?.remember,lua:!!s?.lua,error:null,launch:null,command,...!s && {devices:tailnet()},...answer}});
  });
  const reopen=async more=>{
    answer=more;
    await page.evaluate(()=>document.querySelector("#display").open && document.querySelector("#display-close").click());
    await page.waitForSelector("#display",{state:"hidden"});
    await page.focus("#line");
    await page.keyboard.press("Alt+p");
    await page.click("#pref-mcp");
    await page.waitForFunction(()=>document.querySelector("#mcp-state").textContent!=="Checking access…");
  };
  const text=id=>page.textContent("#mcp-"+id);
  // What a shell hands to the assistant's own command.
  const bin=path.join(home,"bin");
  fs.mkdirSync(bin);
  for (const name of ["claude","codex"])
    fs.writeFileSync(path.join(bin,name),`#!/bin/sh\nprintf '%s\\n' ${name} "$@"\n`,{mode:0o755});
  const typed=line=>execFileSync("/bin/sh",["-c",line],{env:{PATH:bin,HOME:"/wrong"},encoding:"utf8"}).trimEnd().split("\n");
  // SHOTS=folder saves pictures, tall enough for the whole page.
  const shot=async name=>{
    if (!process.env.SHOTS) return;
    for (const [size,width] of [["",920],["-narrow",420]]) {
      await page.setViewportSize({width,height:1500});
      await page.evaluate(()=>{ document.querySelector("#display").style.height="1400px"; });
      await page.screenshot({path:path.join(process.env.SHOTS,`mcp-${name}${size}.png`)});
    }
    await page.evaluate(()=>{ document.querySelector("#display").style.height=""; });
    await page.setViewportSize({width:920,height:700});
  };
  const shown=async(app,hint)=>{
    await page.selectOption("#mcp-app",app);
    for (const id of ["terminal","desktop","other"]) assert.equal(await page.isVisible("#mcp-paste-"+id),id===hint,app+" "+id);
    return text("command");
  };
  await reopen({});
  await page.waitForSelector("#mcp-start:visible");
  assert.equal(await text("launch"),"");
  assert.equal(await text("devices"),"");
  await page.selectOption("#mcp-mode","lua");
  assert.ok(await page.isDisabled("#mcp-start"));
  await page.fill("#mcp-confirm","LUA");
  await page.fill("#mcp-port","0");
  assert.ok(await page.isDisabled("#mcp-start"));
  await page.fill("#mcp-port",String(port));
  const all=[command.program,...args,"--port",String(port)];
  assert.deepEqual(typed(await shown("claude","terminal")),["claude","mcp","add","--scope","user","mist","--",...all]);
  assert.deepEqual(typed(await shown("codex","terminal")),["codex","mcp","add","mist","--",...all]);
  assert.deepEqual(typed("printf '%s\\n' "+await shown("other","other")),all);
  assert.deepEqual(JSON.parse(await shown("desktop","desktop")),{mcpServers:{mist:{command:command.program,args:all.slice(1)}}});
  // The usual port stays out of the command.
  await page.fill("#mcp-port","47652");
  const added=await shown("claude","terminal");
  assert.deepEqual(typed(added).slice(-3),all.slice(0,3));
  await page.evaluate(()=>{ navigator.clipboard.writeText=async t=>{ window.copied=t; }; });
  await page.click("#mcp-copy");
  await page.waitForFunction(()=>document.querySelector("#mcp-copy").textContent==="Copied");
  assert.equal(await page.evaluate(()=>window.copied),added);
  await page.fill("#mcp-port",String(port));
  await page.check("#mcp-remember");
  await page.click("#mcp-start");
  await page.waitForFunction(()=>document.querySelector("#mcp-state").textContent.includes("Lua enabled"));
  assert.deepEqual(last.settings,{enabled:true,lua:true,port,remember:true});
  assert.equal(last.confirmation,"LUA");
  assert.equal(await page.inputValue("#mcp-confirm"),"");
  // A paired device. The typed confirmation does not carry over to another assistant.
  await page.fill("#mcp-confirm","LUA");
  await page.selectOption("#mcp-peer",laptop.address);
  assert.equal(await page.inputValue("#mcp-confirm"),"");
  assert.ok(await page.isDisabled("#mcp-start"));
  assert.deepEqual(await page.locator("#mcp-peer option").allTextContents(),
    ["On this computer","laptop.example.ts.net (100.64.0.7)","100.64.0.9"]);
  assert.ok(await page.isHidden("#mcp-port"));
  const far=["mist-client","--mcp-bridge","--tailscale","100.64.0.2"];
  assert.ok(await page.isVisible("#mcp-where-device"));
  assert.deepEqual(typed(await shown("claude","terminal")),["claude","mcp","add","--scope","user","mist","--",...far]);
  assert.deepEqual(JSON.parse(await shown("desktop","desktop")).mcpServers.mist,{command:far[0],args:far.slice(1)});
  assert.equal(await shown("other","other"),far.join(" "));
  await page.selectOption("#mcp-mode","read");
  await page.click("#mcp-start");
  await page.waitForFunction(()=>document.querySelector("#mcp-state").textContent==="Tailscale 100.64.0.7 · Read only");
  assert.deepEqual(last.settings,{enabled:true,lua:false,port:47652,remember:true,peer:laptop.address});
  assert.equal(await page.inputValue("#mcp-peer"),laptop.address);
  await shot("another-device");
  await page.click("#mcp-stop");
  await page.waitForFunction(()=>document.querySelector("#mcp-state").textContent==="MCP is off");
  assert.equal(last.settings.enabled,false);
  // A launch for another profile is named, as text, and everything still works here.
  await reopen({launch:"<b>Other</b>",command:mist(String.raw`D:\My games\Mist`),devices:tailnet({list:[]})});
  assert.match(await text("launch"),/“<b>Other<\/b>”.*no access to this profile/);
  assert.ok(await page.isEnabled("#mcp-start"));
  // PowerShell and cmd. PowerShell drops bare dashes before a script such as npm's claude.ps1.
  assert.ok(await page.isHidden("#mcp-where-device"));
  assert.equal(await shown("claude","terminal"),
    String.raw`claude mcp add --scope user mist "--" "D:\My games\Mist\mist.exe" --terminal --mcp-bridge`);
  await shot("claude-code");
  assert.equal(JSON.parse(await shown("desktop","desktop")).mcpServers.mist.command,String.raw`D:\My games\Mist\mist.exe`);
  await shot("claude-desktop");
  assert.match(await text("devices"),/No other device is paired yet/);
  assert.equal(await text("pair"),String.raw`.\mist.exe --terminal --mcp-pair ASSISTANT_IP generate`);
  assert.equal(await text("import"),"mist-client --mcp-pair 100.64.0.2 import");
  for (const [folder,line] of [[String.raw`D:\Mist`,String.raw`D:\Mist\mist.exe`],
    [String.raw`D:\it's (new)`,String.raw`"D:\it's (new)\mist.exe"`],
    // Double quotes would let PowerShell read these.
    [String.raw`D:\$it's`,String.raw`'D:\$it''s\mist.exe'`]]) {
    await reopen({command:mist(folder)});
    assert.equal(await shown("other","other"),line+" --terminal --mcp-bridge");
  }
  await reopen({command:null,devices:tailnet({running:false,own:null})});
  assert.equal(await shown("other","other"),"mist-client --mcp-bridge");
  assert.match(await text("devices"),/not running/);
  await reopen({devices:tailnet({installed:false,running:false,own:null,list:[]})});
  assert.equal(await text("pair"),"./mist --terminal --mcp-pair ASSISTANT_IP generate");
  assert.match(await text("devices"),/not installed/);
  await reopen({supported:false,devices:undefined});
  assert.match(await text("origin"),/from the M\*st launcher/);
  assert.ok(await page.isHidden("#mcp-start"));
  assert.deepEqual(errors,[]);
  console.log("MCP access status, CLI stop, hidden input, confirmation, ports, devices and commands passed");
} finally {
  socket?.destroy(); child?.kill(); game.close();
  await browser.close(); fs.rmSync(home,{recursive:true,force:true});
}
