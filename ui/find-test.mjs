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
  const script = path.join(home, "scroll.lua");
  fs.writeFileSync(script,`
    echo("First Sea🌊[1]!\\n")
    echo("Tide lowtide tide_pool étide tide2 tidé TIDE!\\n")
    echo("The harbour master\\n")
    echo("   waits by the harbour\\n")
    echo("master waits\\n")
    echo("Stack a"..string.rep("\\204\\129",300).."\\n")
    for i=1,100 do echo("Main-"..i.."!\\n") end
    echo("Last ")
    echoLink("Sea",function() send("scout",false) end,"Look around")
    echo("🌊[1]!\\n")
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
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const input=page.locator("#find-input");
  const cmd=page.locator("#line");
  const log=page.locator("#log");
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Last Sea"));
  socket.write("\x1b[8mconcealed\x1b[0mvisible suffix a{2}\n");
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("visible suffix"));
  // Shrinking the console keeps the newest line in view, and a scroll event
  // still queued from earlier output does not count as reading back.
  const atEnd=()=>log.evaluate(n=>n.scrollHeight-n.scrollTop-n.clientHeight<=5);
  await page.waitForFunction(()=>{const n=document.querySelector("#log");return n.scrollTop>0&&n.scrollHeight-n.scrollTop-n.clientHeight<=5;});
  await pause(100);
  await log.evaluate(n=>n.style.maxHeight="200px");
  await pause(100);
  assert.ok(await atEnd(),"a shrunk console keeps its newest line in view");
  await log.evaluate(n=>{n.style.maxHeight="120px";n.dispatchEvent(new Event("scroll"));});
  await pause(100);
  assert.ok(await atEnd(),"a queued scroll event does not freeze the console");
  assert.ok(await page.isHidden("#latest"));
  await log.evaluate(n=>n.style.maxHeight="");
  await pause(100);
  // Three hundred accents on one letter stay on their own row.
  const stacked=log.locator("> div",{hasText:"Stack a"}), above=log.locator("> div").first();
  const aboveView=async()=>{ await log.evaluate(n=>n.scrollTop=0); return above.screenshot(); };
  await stacked.waitFor();
  // Not every font stacks them, so paint something that high as well.
  await stacked.evaluate(n=>n.style.textShadow="0 -"+(n.offsetTop-n.parentElement.firstElementChild.offsetTop)+"px red");
  const crowded=await aboveView();
  await stacked.evaluate(n=>n.style.visibility="hidden");
  assert.ok(crowded.equals(await aboveView()),"stacked accents do not cover other rows");
  await stacked.evaluate(n=>n.style.visibility="");
  await page.locator("#latest").click();
  // The page asks once and the client answers when there is news.
  let asked=0;
  page.on("request",request=>{ if(request.url().endsWith("/state")) asked++; });
  await cmd.fill("knock");
  await cmd.press("Enter");
  await until(()=>received.includes("knock"));
  await pause(500);
  asked=0;
  let answered=0,gap=Infinity;
  const isState=request=>request.url().endsWith("/state");
  const onAnswer=request=>{ if(isState(request)) answered=performance.now(); };
  const onAsk=request=>{ if(isState(request)&&answered) gap=Math.min(gap,performance.now()-answered); };
  page.on("requestfinished",onAnswer);
  page.on("request",onAsk);
  await pause(1500);
  assert.ok(asked<=2,"asked "+asked+" times in 1.5 s without news");
  for (let i=0;i<3;i++) { socket.write("news "+i+"\r\n"); await pause(200); }
  page.off("requestfinished",onAnswer);
  page.off("request",onAsk);
  assert.ok(gap<80,"news can wait "+gap+" ms for the page to ask");
  // A client that does not answer is not asked all the time.
  await page.route("**/state",route=>route.abort());
  await pause(400);
  asked=0;
  await pause(1500);
  assert.ok(asked<=2,"asked "+asked+" times in 1.5 s without a client");
  await page.unroute("**/state");
  asked=0;
  await until(()=>asked>=2); // The client answered the first.
  await cmd.fill("remaining draft");
  // The bottom search is usable before invoking Ctrl+F. Search controls
  // never submit the enclosing game command form.
  assert.ok(await input.isVisible());
  assert.ok(await page.isHidden("#find-panel"));
  await page.setViewportSize({width:400,height:600});
  for (const text of ["{", "}", "a{2}"]) {
    await input.fill(text);
    assert.equal(await page.innerText("#find-count"),"1 / 1");
  }
  await input.fill("tide");
  assert.equal(await page.innerText("#find-count"),"7 / 7");
  await page.getByRole("button",{name:"Whole words",exact:true}).click();
  assert.equal(await page.innerText("#find-count"),"2 / 2");
  await page.click("#find-case");
  assert.equal(await page.innerText("#find-count"),"No matches");
  await page.click("#find-case");
  await page.click("#find-regex");
  await input.fill("(Ti|Ho)de");
  assert.equal(await page.innerText("#find-count"),"2 / 2");
  await input.fill("Main-[0-9]{2}");
  assert.equal(await page.innerText("#find-count"),"90 / 90");
  await page.click("#find-word");
  assert.equal(await page.innerText("#find-count"),"91 / 91");
  await input.fill("(x+)+");
  await input.press("Enter");
  assert.equal(await page.innerText("#find-count"),"Unsupported pattern");
  assert.ok(await page.locator("#find-next").isDisabled());
  assert.equal(await input.getAttribute("aria-invalid"),"true");
  await page.click("#find-regex");
  assert.equal(await input.getAttribute("aria-invalid"),"false");
  // A phrase that is wrapped onto the next row, there with an indent.
  await input.fill("harbour master waits");
  assert.equal(await page.innerText("#find-count"),"2 / 2");
  assert.equal(await page.evaluate(()=>[...CSS.highlights.get("console-current")][0].toString()),"harbourmaster waits");
  await input.fill("harbour master");
  assert.equal(await page.innerText("#find-count"),"2 / 2");
  await input.fill("sea");
  await page.click("#find-case");
  assert.equal(await page.innerText("#find-count"),"No matches");
  await page.click("#find-case");
  await page.click("#find-back");
  assert.equal(await page.innerText("#find-count"),"1 / 2");
  await page.click("#find-next");
  assert.equal(await page.innerText("#find-count"),"2 / 2");
  await input.press("Escape");
  assert.ok(await input.isVisible());
  assert.ok(await page.isHidden("#find-panel"));
  assert.ok(!received.includes("remaining draft"));
  assert.equal(await cmd.inputValue(),"remaining draft");
  await page.setViewportSize({width:1180,height:760});
  await cmd.press("Control+f");
  await input.fill("concealed");
  assert.equal(await page.locator("#find-count").textContent(),"No matches");
  await input.fill("sea🌊[1]!");
  assert.equal(await page.locator("#find-count").textContent(),"2 / 2");
  const highlighted=()=>page.evaluate(()=>[...CSS.highlights.get("console-current")][0].toString());
  assert.equal(await highlighted(),"Sea🌊[1]!");
  await input.press("Shift+Enter");
  assert.equal(await page.locator("#find-count").textContent(),"1 / 2");
  assert.equal(await log.evaluate(n=>n.scrollTop),0);
  socket.write("Incoming report\n");
  await pause(300);
  assert.ok(!(await log.textContent()).includes("Incoming report"));
  await input.press("Enter");
  assert.equal(await page.locator("#find-count").textContent(),"2 / 2");
  await page.locator("#log button").click();
  await until(()=>received.includes("scout"));
  await input.press("Escape");
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Incoming report"));
  assert.equal(await cmd.inputValue(),"remaining draft");
  assert.ok(await page.evaluate(()=>!CSS.highlights.has("console-current")));
  await log.evaluate(node=>node.scrollTop=100);
  await page.locator("#latest").waitFor();
  await page.locator("#menu-find").evaluate(button=>button.click());
  await input.fill("First Sea");
  assert.equal(await log.evaluate(node=>node.scrollTop),0);
  await page.locator("#find-close").click();
  assert.equal(await log.evaluate(node=>node.scrollTop),100);
  await page.locator("#latest").click();
  socket.write("filler\n".repeat(850)+"End of watch\n");
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("End of watch"));
  await cmd.press("Control+f");
  await input.fill("concealed");
  await page.locator("#find-earlier").click();
  await page.waitForFunction(()=>document.querySelector("#find-count").textContent==="No earlier matches");
  assert.ok((await log.textContent()).includes("End of watch"));
  await input.fill("sea🌊[1]!");
  assert.equal(await page.locator("#find-count").textContent(),"No matches");
  // Hold a response past cancellation, even if the browser aborts fetch.
  await page.evaluate(() => {
    const fetchPage = window.fetch;
    window.fetch = async (...args) => {
      if (args[0] !== "/scrollback") return fetchPage(...args);
      window.fetch = fetchPage;
      await new Promise(resolve => { window.releasePage = resolve; });
      return Response.json(["Late Sea🌊[1]!"]);
    };
  });
  await page.locator("#find-earlier").click();
  await page.waitForFunction(()=>!!window.releasePage);
  await page.getByRole("button",{name:"Stop", exact:true}).click();
  await page.evaluate(()=>window.releasePage());
  await page.waitForFunction(()=>document.querySelector("#find-earlier").textContent==="Earlier");
  assert.ok((await log.textContent()).includes("End of watch"));
  assert.ok(await page.locator("#find-return").isHidden());
  await input.press("Control+Enter");
  await page.locator("#find-return").waitFor();
  assert.equal(await page.locator("#find-count").textContent(),"2 / 2");
  assert.equal(await highlighted(),"Sea🌊[1]!");
  assert.equal(await log.locator("button").count(),0);
  assert.ok(!(await log.textContent()).includes("concealed"));
  socket.write("New tide\n");
  await page.locator("#find-return").click();
  assert.ok((await log.textContent()).includes("End of watch"));
  await input.press("Escape");
  await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("New tide"));
  assert.ok(await page.locator("#latest").isHidden());
  assert.equal(await cmd.inputValue(),"remaining draft");
  await cmd.press("Control+f");
  await page.click("#find-regex");
  await input.fill("[z-a]");
  assert.ok(await page.locator("#find-earlier").isDisabled());
  await page.click("#find-word");
  await input.fill("Main-[0-9]{2}");
  await input.press("Control+Enter");
  await page.locator("#find-return").waitFor();
  assert.equal(await page.innerText("#find-count"),"90 / 90");
  await input.press("Escape");
  await cmd.press("Control+f");
  for (const mode of ["word","regex"]) assert.equal(await page.getAttribute("#find-"+mode,"aria-pressed"),"false");
  await input.fill("Sea");
  await page.locator("#find-earlier").click();
  await page.locator("#find-return").waitFor();
  socket.write(Buffer.from([255,251,1]));
  await input.waitFor({state:"hidden"});
  assert.equal(await input.inputValue(),"");
  assert.ok(await page.locator("#menu-find").isDisabled());
  // Once the client has ended there is no command line to go back to.
  socket.write(Buffer.from([255,252,1]));
  await page.waitForSelector("#line:not([type=password])");
  await page.click("#window-menu summary");
  await page.click("#menu-find");
  child.kill();
  await page.waitForSelector("#line:disabled",{timeout:15000});
  await input.press("Escape");
  await page.locator("#find-panel").waitFor({state:"hidden"});
  assert.equal(await page.evaluate(()=>document.activeElement.parentElement.id),"window-menu");
  assert.deepEqual(errors,[]);
  console.log("Snapshot find, styled matches, navigation, live resume and hidden input passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
