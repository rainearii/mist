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

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-rows-"));
const server = net.createServer();
let child;
try {
  let socket, diagnostics="";
  server.on("connection", peer => { socket = peer; peer.resume(); });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  child = spawn(binary, ["127.0.0.1",String(server.address().port),"--web","--home",home],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  for (let i=0; !(socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics)); i++) {
    assert.ok(i<200,"Timed out waiting for loopback client");
    await pause(50);
  }
  const page=await browser.newPage({viewport:{width:1180,height:760}});
  const errors=[];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const shows=text=>page.waitForFunction(text=>document.querySelector("#log").textContent.includes(text),text);
  // More lines than the page keeps, so that every new line pushes one out.
  for (let i=0; i<1000; i+=100) {
    socket.write(Array.from({length:100},(_,n)=>`Row-${i+n}.\r\n`).join(""));
    await shows(`Row-${i+99}.`);
  }
  const count=await page.evaluate(()=>{
    const rows=[...document.querySelector("#log").children];
    for (const row of rows) row.wasHere=row.textContent;
    return rows.length;
  });
  assert.ok(count>100&&count<1000,"the page keeps the newest rows only");
  for (let i=1000; i<1010; i++) {
    socket.write(`Row-${i}.\r\n`);
    await shows(`Row-${i}.`);
  }
  const rows=await page.evaluate(()=>[...document.querySelector("#log").children].map(row=>[row.textContent,row.wasHere]));
  const kept=rows.filter(([,was])=>was!==undefined);
  assert.ok(kept.length>=count-12,`rows are moved, not drawn again: ${kept.length} of ${count}`);
  for (const [now,was] of kept) assert.equal(now,was);
  const numbers=rows.flatMap(([text])=>text.match(/Row-(\d+)\./)?.[1]??[]).map(Number);
  assert.deepEqual(numbers,numbers.map((_,i)=>1010-numbers.length+i),"the rows are in order");
  assert.deepEqual(errors,[]);
  console.log("Rows that stay on the page are not drawn again");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
