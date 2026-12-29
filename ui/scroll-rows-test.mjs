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
  const kept=rows.filter(([now,was])=>now===was).length, used=rows.filter(([now,was])=>was!==undefined&&now!==was).length;
  assert.ok(kept>=count-12,`rows are moved, not drawn again: ${kept} of ${count}`);
  assert.ok(used>=8,`rows that went away are used for new text: ${used}`);
  const numbers=rows.flatMap(([text])=>text.match(/Row-(\d+)\./)?.[1]??[]).map(Number);
  assert.deepEqual(numbers,numbers.map((_,i)=>1010-numbers.length+i),"the rows are in order");

  // A row that is used again looks like a new one, whatever it held before.
  const looks=["plain","\x1b[1;31mbold red\x1b[0m then plain","\x1b[5;3;42mblinks\x1b[0m","","\x1b[4mone\x1b[0m two \x1b[9mthree\x1b[0m","a"+"\u0301".repeat(9)];
  await page.evaluate(()=>HighlightPaint.configure({groups:[],rules:[{enabled:true,group:null,pattern:"plain",kind:"substring",
    caseSensitive:true,style:{fg:"#123456",bg:"",bold:true,italic:false,underline:false,strike:false,wholeLine:false,firstOnly:false}}]})).catch(()=>{});
  for (const step of [1,7,250,251,3,253]) {
    socket.write(Array.from({length:step},(_,n)=>looks[(n*5+step)%looks.length]+"\r\n").join("")+`Look-${step}.\r\n`);
    await shows(`Look-${step}.`);
  }
  const html=()=>page.evaluate(()=>[...logView.children].map(row=>{
    row.normalize();
    for (const node of [row,...row.querySelectorAll("*")]) for (const name of ["class","style"]) {
      const value=node.getAttribute(name);
      node.removeAttribute(name);
      if (value) node.setAttribute(name,value);
    }
    return [row.className,row.getAttribute("style"),row.dataset.row,row.dataset.origin,row.innerHTML].join("|");
  }));
  const again=await html();
  await page.evaluate(()=>{logView.replaceChildren(); renderLog(current.lines)});
  const fresh=await html();
  assert.deepEqual(again.filter((row,i)=>row!==fresh[i]).slice(0,3),fresh.filter((row,i)=>row!==again[i]).slice(0,3),"a row used again looks like a new one");

  // Selected text never turns into other text.
  await page.evaluate(()=>getSelection().selectAllChildren(logView.children[logView.children.length-3]));
  const selected=await page.evaluate(()=>String(getSelection()).trim());
  socket.write("Other text.\r\n".repeat(400)+"Selected-done.\r\n");
  await shows("Selected-done.");
  const after=await page.evaluate(()=>String(getSelection()).trim());
  assert.ok(after===""||after===selected,`selected ${selected}, then ${after}`);
  await page.evaluate(()=>getSelection().removeAllRanges());

  // Text that arrives at once also shows at once, not its first part first.
  await page.evaluate(()=>{window.seen=[]; const draw=update; update=state=>{seen.push(state.lines.map(row=>row[0]?.text).join("|")); return draw(state)}});
  let whole=0;
  for (let i=0; i<6; i++) {
    await pause(150);
    socket.write(Array.from({length:110},(_,n)=>`Burst-${i}-${n}. ${"x".repeat(90)}\r\n`).join(""));
    await shows(`Burst-${i}-109.`);
    whole+=await page.evaluate(i=>seen.find(text=>text.includes(`Burst-${i}-`)).includes(`Burst-${i}-109.`),i);
  }
  assert.ok(whole>=4,`${whole} of 6 bursts came whole`);
  assert.deepEqual(errors,[]);
  console.log("Rows that stay on the page are not drawn again");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
