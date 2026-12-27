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
  const xml=path.join(home,"Menus.xml");
  fs.writeFileSync(xml,`<MudletPackage><ActionPackage><ActionGroup><name>Group</name>
    <ActionGroup><name>Party</name>
      <ActionGroup><name>Orders</name>
        <Action isPushButton="yes"><name>Follow</name>
        <commandButtonDown>follow</commandButtonDown><commandButtonUp>stop</commandButtonUp></Action>
      </ActionGroup>
      <Action isActive="no"><name>Ignored</name></Action>
    </ActionGroup>
  </ActionGroup></ActionPackage></MudletPackage>`);
  const script = path.join(home, "actions.lua");
  fs.writeFileSync(script,`
    local bar=assert(tempButtonToolbar("Travel",1,1))
    local look=assert(tempButton("Travel","Look",0))
    assert(not tempButton("Travel","Look",0))
    assert(not tempButton("Look","No",0))
    assert(not getButtonState(look))
    assert(exists(bar,"button")==1 and ancestors(look,"button")[1].id==bar)
    assert(setButtonStyleSheet("Look","QPushButton { color: #fedcba; }"))
    registerAnonymousEventHandler("sysButtonClicked",function(_,id,name)
      if id==look and name=="Look" and getButtonState()==1 then
        send("look",false)
        hideToolBar("Travel")
      end
    end)
    tempExactMatchTrigger("restore",function() showToolBar("Travel") end)
  `);
  let socket, diagnostics="", received="";
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => received += bytes.toString());
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  child = spawn(binary, ["127.0.0.1",String(server.address().port),"--web","--home",home,"--script",script,"--package",xml],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
  const page=await browser.newPage({viewport:{width:1180,height:760}});
  const errors=[];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  const look=page.locator('#buttons-1 [aria-label="Travel"] button');
  assert.equal(await look.textContent(),"Look");
  assert.equal(await look.evaluate(node=>getComputedStyle(node).color),"rgb(254, 220, 186)");
  await look.click();
  await until(()=>received.includes("look\r\n"));
  await look.waitFor({state:"detached"});
  socket.write("restore\n");
  await look.waitFor();
  const party=page.getByRole("button",{name:"Party"});
  const menu=page.getByRole("dialog",{name:"Party"});
  await party.click();
  await menu.waitFor();
  assert.equal(await menu.getByText("Ignored").count(),0);
  await menu.getByRole("button",{name:"Orders"}).click();
  await menu.getByRole("button",{name:"Follow",pressed:false}).click();
  await until(()=>received.includes("follow\r\n"));
  await menu.waitFor({state:"hidden"});
  await page.waitForSelector('.legacy-menu button[aria-pressed="true"]',{state:"attached"});
  await party.click();
  await menu.getByRole("button",{name:"Orders"}).click();
  await menu.getByRole("button",{name:"Follow",pressed:true}).click();
  await until(()=>received.includes("stop\r\n"));
  await page.waitForSelector('.legacy-menu button[aria-pressed="false"]',{state:"attached"});
  await party.click();
  await page.keyboard.press("Escape");
  await menu.waitFor({state:"hidden"});
  await party.click();
  assert.equal(received,"look\r\nfollow\r\nstop\r\n");
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#line[type=password]");
  assert.ok(await look.isDisabled());
  await menu.waitFor({state:"hidden"});
  assert.ok(await party.isDisabled());
  assert.deepEqual(errors,[]);
  console.log("Legacy button clicks, styles, visibility and password guard passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
