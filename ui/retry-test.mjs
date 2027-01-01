// The bar that counts down to the next try, its buttons, and the alert when the
// game is back. SHOTS saves pictures.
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
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-retry-"));
async function until(check, message) {
  for (let i=0; i<600; i++) {
    if (await check()) return;
    await pause(50);
  }
  throw Error(message);
}

// A game that can be lost, and a page watching it. The cases share nothing, so they run side by side.
const cases = [];
const play = (name, args, run) => cases.push(playing(name,args,run));
async function playing(name, args, run) {
  const sockets = [];
  let port = 0, short = false;
  const server = net.createServer(socket => {
    sockets.push(socket);
    socket.on("error",()=>{});
    if (short) setTimeout(()=>socket.destroy(),300);
    else socket.write("Welcome\r\n");
  });
  const up = async () => { server.listen(port,"127.0.0.1"); await once(server,"listening"); port = server.address().port; };
  const down = async () => { const closed = once(server,"close"); server.close(); sockets.at(-1).destroy(); await closed; };
  await up();
  const child = spawn(binary,["127.0.0.1",String(port),"--web","--no-browser","--home",path.join(home,name),...args],
    {stdio:["ignore","ignore","pipe"]});
  let diagnostic = "";
  child.stderr.on("data",bytes=>diagnostic+=bytes);
  const page = await browser.newPage({viewport:{width:1180,height:760},colorScheme:"dark"});
  try {
    await until(()=>sockets.length===1 && /Console: \S+#[0-9a-f]{64}/.test(diagnostic),diagnostic);
    page.setDefaultTimeout(8000);
    const errors = [];
    page.on("pageerror",error=>errors.push(error));
    await page.goto(diagnostic.match(/Console: (\S+)/)[1]);
    await page.waitForSelector("#line:enabled");
    assert.ok(await page.isHidden("#retry-bar"));
    await run({
      page, child, sockets, up, down, bar:page.locator("#retry-bar"), text:page.locator("#retry-text"),
      shorten:on=>{ short = on; },
      cards:()=>page.locator("#notifications").getByText("Connected again").count(),
      online:()=>page.waitForFunction(()=>document.getElementById("status").textContent==="Connected",null,{timeout:20000}),
      // Headless pages can all appear focused, so give the signal by hand.
      look:on=>page.evaluate(on => {
        if (on) delete document.hasFocus; else document.hasFocus=()=>false;
        window.dispatchEvent(new Event(on?"focus":"blur"));
      },on),
    });
    assert.deepEqual(errors,[]);
    await page.unrouteAll({behavior:"ignoreErrors"});
    if (child.exitCode===null) {
      const exited = once(child,"exit");
      await quit(diagnostic);
      await exited;
    }
  } finally {
    await page.unrouteAll({behavior:"ignoreErrors"});
    child.kill();
    for (const socket of sockets) socket.destroy();
    if (server.listening) server.close();
    await page.close();
  }
}
// The page as it is during an attempt that takes a while.
// The client may be gone when a request goes on: only after `leaving` says that it was told to quit.
const dial = (page, leaving=()=>false) => page.route("**/state",async route => {
  await pause(100); // The page does not have this state's tag, so the client would not wait.
  const headers = {...route.request().headers()};
  delete headers["if-none-match"];
  let response, state;
  try {
    response = await route.fetch({headers});
    state = await response.json();
  } catch (error) {
    if (!leaving()) throw error;
    return route.abort();
  }
  await route.fulfill({response,headers:{...response.headers(),etag:'"dialing"'},
    json:{...state,startupIdle:{canDial:false},retry:{...state.retry,at:null}}});
});
const waiting = /^Trying again in \d+ s\. Attempt (\d+) of 34\.$/;
const attempt = async (page, least) => page.waitForFunction(least => {
  const found = /Trying again in \d+ s\. Attempt (\d+)/.exec(document.getElementById("retry-text").textContent);
  return found && +found[1] >= least;
},least,{timeout:20000});

try {
  play("counting",["--reconnect"],async ({page,sockets,up,down,bar,text,online,cards}) => {
    sockets[0].write("Trying again in 99 s. Attempt 1 of 1.\r\n");
    await page.waitForFunction(()=>document.getElementById("log").textContent.includes("99 s"));
    assert.ok(await bar.isHidden(),"the game can show the bar");
    await page.evaluate(() => {
      window.said = [];
      new MutationObserver(()=>said.push(document.getElementById("status").textContent))
        .observe(document.getElementById("status"),{childList:true,characterData:true,subtree:true});
    });
    await down();
    await attempt(page,3);
    assert.match(await text.textContent(),waiting);
    assert.match(await page.textContent("#log"),/Reconnecting in 5s\. Type \/reconnect to try now\./);
    // It counts between two answers from the client, and only the number changes.
    const first = await text.textContent();
    await page.waitForFunction(first=>document.getElementById("retry-text").textContent!==first,first);
    assert.match(await text.textContent(),/Trying again in [1-4] s\. Attempt 3 of 34\./);
    // Screen readers hear the state once, never the seconds or each attempt.
    assert.equal(await bar.evaluate(bar=>!!bar.closest("[aria-live],[role=status],[role=alert],[role=log]") ||
      !!bar.querySelector("[aria-live],[role=status],[role=alert]")),false);
    assert.deepEqual([...new Set(await page.evaluate(()=>said))],["Reconnecting"]);
    await attempt(page,4);
    if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"retry-waiting-dark.png")});

    // Try now, by keyboard. The focus stays there while attempts fail.
    await page.focus("#retry-now");
    await page.keyboard.press("Enter");
    await attempt(page,1);
    await page.waitForFunction(()=>/Attempt 1 /.test(document.getElementById("retry-text").textContent));
    await attempt(page,2);
    assert.equal(await page.evaluate(()=>document.activeElement.id),"retry-now");
    // Also when an attempt takes a while: on loopback it fails at once.
    await dial(page);
    await text.filter({hasText:"Connecting…"}).waitFor();
    assert.equal(await page.getAttribute("#retry-now","aria-disabled"),"true");
    await page.unrouteAll({behavior:"wait"});
    await text.filter({hasText:"Trying again"}).waitFor();
    assert.equal(await page.evaluate(()=>document.activeElement.id),"retry-now");

    // Stop trying, by keyboard. The game returns and nobody dials it.
    await page.focus("#retry-stop");
    await page.keyboard.press("Enter");
    await page.waitForFunction(()=>document.getElementById("retry-text").textContent==="Disconnected.");
    assert.equal(await page.evaluate(()=>document.activeElement.id),"retry-now");
    assert.equal(await page.textContent("#retry-now"),"Reconnect");
    assert.ok(await page.isHidden("#retry-stop"));
    if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"retry-stopped-dark.png")});
    const before = sockets.length;
    await up();
    await pause(6500);
    assert.equal(sockets.length,before,"dialled after Stop trying");
    await page.keyboard.press("Enter");
    await online();
    assert.ok(await bar.isHidden());
    assert.equal(await page.evaluate(()=>document.activeElement.id),"line");
    await pause(6000);
    assert.equal(await cards(),0,"alerted for a connection made by hand");
  });

  play("back",["--reconnect"],async ({page,sockets,up,down,online,cards,look,shorten}) => {
    const lose = async () => { await down(); await attempt(page,1); await up(); await online(); };
    // Looking at Mist: the page itself shows it.
    await lose();
    await pause(6000);
    assert.equal(await cards(),0,"alerted while the player is looking");

    // A server that drops each connection at once never counts as back.
    await look(false);
    shorten(true);
    const before = sockets.length;
    sockets.at(-1).destroy();
    await until(()=>sockets.length>=before+3,"no new attempts");
    assert.equal(await cards(),0,"alerted in a drop loop");
    shorten(false);
    const short = sockets.length;
    await until(()=>sockets.length>short,"not back");
    await online();
    await pause(2000);
    assert.equal(await cards(),0,"alerted before the connection held");
    await until(async ()=>await cards()===1,"no alert");
    assert.match(await page.title(),/^●/);
    if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"retry-back-dark.png")});

    // Lost and back again, still nobody looking: one alert is enough.
    await lose();
    await pause(6500);
    assert.equal(await cards(),1,"a second alert before the player looked");
    // They look during an outage and leave again: the next return is news.
    await page.locator("#notifications button").click();
    await until(async ()=>await cards()===0,"card stays");
    await down();
    await attempt(page,1);
    await look(true);
    await pause(1200);
    await look(false);
    await pause(300);
    await up();
    await online();
    await until(async ()=>await cards()===1,"no alert after looking");
  });

  // A script asks for the connection. Stop trying ends that wait as well.
  const script = path.join(home,"again.lua");
  fs.writeFileSync(script,`registerAnonymousEventHandler("sysDisconnectionEvent",function() if not asked then asked=true; reconnect() end end)`);
  play("script",["--script",script],async ({page,sockets,up,down,text}) => {
    await down();
    await page.waitForFunction(()=>/Attempt [12] of 3\./.test(document.getElementById("retry-text").textContent));
    await page.click("#retry-stop");
    await page.waitForFunction(()=>document.getElementById("retry-text").textContent==="Disconnected.");
    const before = sockets.length;
    await up();
    await pause(4000);
    assert.equal(sockets.length,before,"the script's wait went on");
    assert.equal(await text.textContent(),"Disconnected.");
  });
  // Disconnect also ends the session while Mist waits, and while it dials.
  for (const dialing of [false,true]) play("end"+dialing,["--reconnect"],async ({page,child,text,down}) => {
    let leaving = false;
    await down();
    await attempt(page,1);
    if (dialing) {
      await dial(page,()=>leaving);
      await text.filter({hasText:"Connecting…"}).waitFor();
    }
    page.on("dialog",dialog=>dialog.accept());
    const exited = once(child,"exit");
    leaving = true;
    await page.keyboard.press("Alt+d");
    assert.equal((await Promise.race([exited,pause(8000).then(()=>["still open"])]))[0],0);
    await page.waitForSelector("#quit:disabled",{state:"attached"});
  });
  // All of them end first, so that no client is left behind.
  for (const done of await Promise.allSettled(cases)) if (done.reason) throw done.reason;
  console.log("Reconnect countdown, Try now, Stop trying and one alert when the game is back passed");
} finally {
  await browser.close();
  fs.rmSync(home,{recursive:true,force:true});
}
