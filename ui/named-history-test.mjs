// Exercise opted-in package fields across two real browser sessions.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mist-named-history-"));
const server = net.createServer();
const saved = path.join(home, "history.json");
const script = path.join(home, "actions.lua");
async function until(ok) {
  for (let i=0;i<200;i++) {
    if (ok()) return;
    await pause(50);
  }
  throw Error("Timed out waiting for the loopback client");
}
server.listen(0,"127.0.0.1");
await once(server,"listening");
try {
  for (const round of [1,2]) {
    fs.writeFileSync(script,`
      assert(createCommandLine("notes",0,10,200,30))
      assert(createCommandLine("chat",0,60,200,30))
      assert(not getSaveCommandHistory("notes"))
      if ${round} == 1 then assert(setSaveCommandHistory("chat",true)) end
      assert(getSaveCommandHistory("chat"))
    `);
    const peer = once(server,"connection");
    let stderr="", received="";
    const child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser",
      "--home",home,"--history",saved,"--script",script],{env:{...process.env,HOME:home},stdio:["ignore","ignore","pipe"]});
    child.stderr.on("data",data=>stderr+=data);
    let socket;
    try {
      await until(() => {
        if (child.exitCode !== null) throw Error(stderr.replace(/#[0-9a-f]{64}/g, "#redacted"));
        return /Console: (\S+#[0-9a-f]{64})/.test(stderr);
      });
      [socket]=await peer;
      socket.on("data",data=>received+=data);
      const page=await browser.newPage();
      page.setDefaultTimeout(5000);
      await page.goto(stderr.match(/Console: (\S+#[0-9a-f]{64})/)[1]);
      const chat=page.locator('.widget[data-name="chat"] input:enabled');
      const notes=page.locator('.widget[data-name="notes"] input:enabled');
      await chat.waitFor();
      if (round===1) {
        for (const [field,command] of [[notes,"transient"],[chat,"north"],[chat,"login test fake"]]) {
          await field.fill(command);
          await field.press("Enter");
          await until(()=>received.includes(command+"\r\n"));
        }
        // Saving happens on its own thread, after the command has gone out.
        const saves=()=>fs.readdirSync(home).filter(f=>/^history\.json\.line-[0-9a-f]{64}$/.test(f));
        await until(()=>saves().length>0);
        const files=saves();
        assert.equal(files.length,1);
        assert.deepEqual(JSON.parse(fs.readFileSync(path.join(home,files[0]))).lines,["north"]);
        assert.deepEqual(JSON.parse(fs.readFileSync(saved)).lines,[]);
      }
      if (round===2) {
        await chat.press("ArrowUp");
        await chat.press("ArrowUp");
      }
      await chat.press("ArrowUp");
      assert.equal(await chat.inputValue(),"north");
      assert.deepEqual(await chat.evaluate(n=>[n.selectionStart,n.selectionEnd]),[0,5]);
      if (round===1) {
        for (const command of ["who","score"]) {
          await chat.fill(command);
          await chat.press("Enter");
          await until(()=>received.includes(command+"\r\n"));
        }
        await chat.fill("wh");
        await chat.press("ArrowUp");
        assert.equal(await chat.inputValue(),"who");
        assert.deepEqual(await chat.evaluate(n=>[n.selectionStart,n.selectionEnd]),[2,3]);
        await chat.press("ArrowDown");
        assert.equal(await chat.inputValue(),"wh");
        await chat.fill("no");
        await chat.press("ArrowUp");
        assert.equal(await chat.inputValue(),"north");
        await until(()=>fs.readdirSync(home).filter(f=>f.startsWith("history.json.line-"))
          .some(f=>JSON.parse(fs.readFileSync(path.join(home,f))).lines.length===3));
      }
      if (round===2) {
        await notes.press("ArrowUp");
        assert.equal(await notes.inputValue(),"");
        await page.locator("#line").press("ArrowUp");
        assert.equal(await page.locator("#line").inputValue(),"");
        // The start of a command recalls only the commands that begin with it.
        const line=page.locator("#line");
        for (const command of ["who list","who","WHisper","who","score"]) {
          const before=received.length;
          await line.fill(command);
          await line.press("Enter");
          await until(()=>received.slice(before).includes(command+"\r\n"));
          await page.waitForFunction(text=>commands.at(-1)===text,command);
        }
        const step=async(key,value,start,end=value.length)=>{
          await line.press(key);
          assert.deepEqual(await line.evaluate(n=>[n.value,n.selectionStart,n.selectionEnd]),[value,start,end]);
        };
        await line.fill("wh");
        await step("ArrowUp","who",2);
        await step("ArrowUp","who list",2);
        await step("ArrowUp","who list",2);
        await step("ArrowDown","who",2);
        await step("ArrowDown","wh",2);
        // Typing over the completed part starts again from the new text.
        await step("ArrowUp","who",2);
        await line.press("i");
        await step("ArrowUp","whi",3);
        await line.fill("who");
        await step("ArrowUp","who list",3);
        await line.press("Enter");
        await until(()=>received.endsWith("who list\r\n"));
        await page.waitForFunction(()=>commands.at(-1)==="who list");
        // A sent command stays selected, so Up still walks every command.
        await step("ArrowUp","who list",0);
        await step("ArrowUp","score",0);
        // So does an empty or wholly selected line.
        await line.fill("");
        await step("ArrowUp","who list",0);
        await step("ArrowUp","score",0);
        await line.fill("wh");
        await line.selectText();
        await step("ArrowUp","who list",0);
        await step("ArrowUp","score",0);
        // So does turning off the selection of recalled commands.
        assert.deepEqual(await page.evaluate(()=>{
          const input=document.createElement("input"), walk={index:0,draft:"",prefix:"",shown:""};
          input.value="wh";
          input.setSelectionRange(2,2);
          Widgets.recallSelection(false);
          walk.index=2;
          Widgets.walkHistory(["who","score"],walk,input,true);
          Widgets.recallSelection(true);
          return [input.value,input.selectionStart];
        }),["score",5]);
      }
      await page.close();
    } finally {
      socket?.destroy();
      if (child.exitCode===null && child.signalCode===null) {
        const done=once(child,"exit");
        child.kill();
        await done;
      }
    }
  }
  console.log("Named command history opt-in, isolation, credential filtering and restart passed");
} finally {
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true,force:true});
}
