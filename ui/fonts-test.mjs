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
import { quit } from "./quit.mjs";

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
let child, socket;
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const archive = path.join(home,"mist-font-hack.zip");
  for (const round of [1,2]) {
    let diagnostics="";
    const peer=once(server,"connection");
    child=spawn(binary,["127.0.0.1",String(server.address().port),"--web","--home",home],
      {stdio:["ignore","ignore","pipe"]});
    child.stderr.on("data",chunk=>diagnostics+=chunk.toString());
    await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostics));
    [socket]=await peer;
    const page=await browser.newPage();
    page.setDefaultTimeout(8000);
    const errors=[];
    page.on("pageerror",e=>errors.push(e.message));
    // A font that loads after the first lines. Much wider, so any other width shows.
    let cols;
    page.on("request",request=>{
      const post=request.url().endsWith("/input")&&request.postDataJSON();
      if (post?.type==="resize") cols=post.cols;
    });
    if (round===2) await page.route("**/font-packs",async route=>{
      if (route.request().method()==="POST") await pause(800);
      await route.continue();
    });
    if (round===2) await page.addInitScript(()=>{
      const Face=FontFace;
      globalThis.FontFace=class extends Face {
        constructor(name,data,more) {
          const font=new DataView(data);
          for (let at=12;;at+=16) if (font.getUint32(at)===0x68656164) { // The table "head".
            const units=font.getUint32(at+8)+18;
            font.setUint16(units,font.getUint16(units)/2);
            break;
          }
          super(name,data,more);
        }
      };
    });
    await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
    await page.waitForSelector("#line:enabled");
    async function openPicker() {
      await page.locator("#line").press("Alt+p");
      await page.click("#pref-appearance");
      await page.waitForFunction(()=>document.querySelector("#font-matches").length>0);
      await page.fill("#font-search","Hack");
      await page.check("#font-ready");
      assert.equal(await page.locator("#font-matches option").count(),1);
      assert.match(await page.innerText("#font-license"),/Bitstream/);
    }
    const loaded=()=>Array.from(document.fonts).filter(f=>f.family.includes("Mist Profile Hack")&&f.status==="loaded").length===4;
    if (round===1) {
      await openPicker();
      // Explicit opt-in for external downloads. The standard test is offline.
      if (process.env.MIST_TEST_FONT_DOWNLOADS==="1") {
        const packs=JSON.parse(fs.readFileSync(path.join(import.meta.dirname,"../crates/mud-client/fonts/packs.json")));
        for (const {name,files} of packs) {
          if (name==="Hack") continue;
          await page.fill("#font-search",name);
          await page.selectOption("#font-matches",{label:name});
          await page.click("#font-install");
          await page.waitForSelector("#font-install:enabled",{timeout:135000});
          const count=await page.evaluate(name=>Array.from(document.fonts)
            .filter(f=>f.family.includes("Mist Profile "+name)&&f.status==="loaded").length,name);
          assert.equal(count,files.length-1,name+" — "+await page.textContent("#font-progress"));
        }
        console.log("All downloadable font faces loaded");
      }
      await page.fill("#font-search","Luculent");
      assert.ok(await page.isHidden("#font-install"));
      await page.fill("#font-search","Hack");
      await page.click("#font-install");
      await page.waitForFunction(loaded);
      assert.ok(fs.existsSync(archive));
      assert.match(await page.locator("#pref-sample").evaluate(n=>n.style.fontFamily),/Mist Profile Hack/);
      await page.click("#display-save");
      await page.waitForSelector("#display",{state:"hidden"});
      assert.equal(JSON.parse(fs.readFileSync(path.join(home,"display.json"))).interface.family,"portable");
    } else {
      await until(()=>cols);
      const early=cols;
      await page.waitForFunction(loaded);
      assert.match(await page.locator("#log").evaluate(n=>getComputedStyle(n).fontFamily),/Mist Profile Hack/);
      const fits=await page.locator("#log").evaluate(log=>{
        const css=getComputedStyle(log), pen=document.createElement("canvas").getContext("2d");
        pen.font=css.fontSize+" "+css.fontFamily;
        const width=log.clientWidth-parseFloat(css.paddingLeft)-parseFloat(css.paddingRight);
        return Math.floor((width-.5)/pen.measureText("M").width);
      });
      assert.ok(early>fits*1.5,`${early} columns before the font loaded, ${fits} after`);
      for (let i=0;cols!==fits&&i<20;i++) await pause(50);
      assert.equal(cols,fits,"columns after the font loaded");
      await openPicker();
      assert.ok(await page.isDisabled("#font-remove"));
      await page.selectOption("[name=family]","default");
      await page.click("#display-save");
      await page.waitForSelector("#display",{state:"hidden"});
      await openPicker();
      page.once("dialog",dialog=>dialog.accept());
      await page.click("#font-remove");
      await until(()=>!fs.existsSync(archive));
      await page.waitForSelector("#font-remove",{state:"hidden"});
      assert.equal(await page.evaluate(loaded),false);
    }
    assert.deepEqual(errors,[]);
    const exited=once(child,"exit");
    await quit(diagnostics);
    await exited;
    await page.close();
    child=null;
  }
  console.log("Offline Hack installation, four faces, profile save, restart and confirmed removal passed");
}finally{
  socket?.destroy();
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
