// Real-clock smoke test. Run the client and Node in the same local time zone.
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
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-clock-"));
const file = path.join(home,"mist-automation.json");
const server = net.createServer();
let child, socket;
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  let definitions = {version:1,triggers:[],aliases:[],timers:["daily","single"].map(name=>({
    name, parent:null, enabled:true, source:'send("clock-'+name+'", false)', data:{at:0,onceAt:name==="single"}
  }))};
  for (const restart of [false,true]) {
    // Move both deadlines forward on restart, preserving the saved enabled
    // flags. Only the repeating timer may send anything the second time.
    const target = new Date(Date.now()+5000);
    const at = ((target.getHours()*60+target.getMinutes())*60+target.getSeconds())*1000+target.getMilliseconds();
    for (const timer of definitions.timers) timer.data.at=at;
    fs.writeFileSync(file,JSON.stringify(definitions));
    const peer=once(server,"connection",{signal:AbortSignal.timeout(15000)});
    child=spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home,"--automation",file],
      {stdio:["ignore","ignore","pipe"]});
    let diagnostics="";
    child.stderr.on("data",chunk=>diagnostics+=chunk);
    const exit=once(child,"exit");
    [socket]=await peer;
    let received="", first;
    socket.on("data",bytes=>{
      received+=bytes.toString("latin1");
      if (received.includes("clock-")) first ??= Date.now();
    });
    assert.ok(Date.now()<target.getTime(),"client launched too late for test deadline");
    while (Date.now()<target.getTime()+4000 && !received.includes("clock-daily")) await pause(25);
    await pause(350);
    assert.ok(first>=target.getTime(),"clock did not fire at the expected local deadline");
    assert.equal(received.split("clock-daily").length-1,1);
    assert.equal(received.split("clock-single").length-1,restart?0:1);
    await quit(diagnostics);
    const [code]=await Promise.race([exit,pause(10000,null,{ref:false}).then(()=>{throw Error("Client did not exit");})]);
    assert.equal(code,0);
    child=null;
    definitions=JSON.parse(fs.readFileSync(file,"utf8"));
    assert.deepEqual(definitions.timers.map(t=>t.enabled),[true,false]);
  }
  console.log("Local clock deadlines, daily repeat and one-shot disarming across restart passed");
} finally {
  socket?.destroy();
  child?.kill();
  server.close();
  fs.rmSync(home,{recursive:true,force:true});
}
