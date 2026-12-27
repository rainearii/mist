// A replacement Lua VM can reuse IDs. Reset the attached view without
// replacing its authenticated loopback endpoint or the live game socket.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

const browser=await chromium.launch({executablePath:process.env.CHROMIUM});
const home=fs.mkdtempSync(path.join(os.tmpdir(),"mud-reset-"));
const server=net.createServer();
let child, peer, log="",received="", connections=0;
async function until(fn){
  for(let i=0;i<400;i++){if(fn())return;await pause(50);}
  throw Error("Timed out waiting for profile reset");
}
try{
  server.on("connection",socket=>{
    connections++;
    peer=socket;
    socket.on("data",bytes=>received+=bytes.toString());
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  const script=path.join(home,"reset.lua");
  fs.writeFileSync(script,`
    tempExactMatchTrigger("refresh",function() assert(resetProfile()) end)
    registerAnonymousEventHandler("sysLoadEvent",function(_,fresh)
      assert(not fresh)
      send("loaded",false)
      echo("new profile ready\\n")
    end)
    tempAlias("^test$",function() send("after",false) end)
  `);
  const binary=process.env.MUD_CLIENT??path.join(import.meta.dirname,"../target/debug/mist-client");
  child=spawn(binary,["127.0.0.1",String(server.address().port),"--web","--home",home,"--script",script],{stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",bytes=>log+=bytes.toString());
  await until(()=>peer&&/Console: .*#[0-9a-f]{64}/.test(log));
  const page=await browser.newPage();
  const address=log.match(/Console: (\S+)/)[1];
  await page.goto(address);
  const line=page.locator("#line");
  await line.fill("discard me");
  peer.write("refresh\r\n");
  await until(()=>received.includes("loaded\r\n"));
  await page.locator("#log").getByText("new profile ready",{exact:false}).first().waitFor({timeout:15000});
  assert.equal(page.url(),new URL(address).origin+"/");
  assert.equal(await line.inputValue(),"");
  await line.fill("test");
  await line.press("Enter");
  await until(()=>received.includes("after\r\n"));
  assert.equal(connections,1);
  console.log("Fresh profile and widget state on the same connection passed");
}finally{
  child?.kill();
  peer?.destroy();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
