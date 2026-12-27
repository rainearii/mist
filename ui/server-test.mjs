// Exercise a game link against two disposable local servers.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-link-"));
const first = net.createServer(), second = net.createServer();
let child, peer, next, diagnostics = "", received = "";
async function until(fn) {
  for (let n = 0; n < 200; ++n) {
    if (fn()) return;
    await pause(50);
  }
  throw Error("Timed out waiting for local game");
}

try {
  first.on("connection", socket => {
    peer = socket;
    socket.on("data", bytes => received += bytes.toString());
  });
  second.on("connection", socket => {
    next = socket;
    socket.on("data", bytes => received += bytes.toString());
  });
  for (const server of [first, second]) {
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
  }
  const script = path.join(home, "travel.lua");
  const history = path.join(home, "history.json");
  const target = "127.0.0.1:" + second.address().port;
  fs.writeFileSync(script, `
    assert(getProfileTabNumber()==1)
    tempExactMatchTrigger("travel",function()
      connectFromGameLink("telnet://${target}")
    end)
  `);
  const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
  child = spawn(binary, ["127.0.0.1", String(first.address().port), "--web", "--home", home,
    "--script", script, "--history", history], {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => peer && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
  const page = await browser.newPage();
  page.setDefaultTimeout(10000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const input = page.locator("#line");
  await input.fill("north");
  await input.press("Enter");
  await until(() => received.includes("north\r\n"));
  peer.write("travel\r\n");
  const dialog = page.locator("#game-link");
  await dialog.waitFor();
  assert.ok((await dialog.innerText()).includes(target));
  assert.ok((await dialog.innerText()).includes("Unencrypted"));
  assert.equal(await page.evaluate(() => document.activeElement.id), "decline-game");
  await page.keyboard.press("Escape");
  await dialog.waitFor({state:"hidden"});
  await input.fill("old draft");
  assert.equal(next, undefined);
  peer.write("travel\r\n");
  await page.locator("#accept-game").click();
  await until(() => !!next);
  await page.waitForFunction(host => document.querySelector("#host").textContent === host, target);
  assert.equal(await input.inputValue(), "");
  await input.press("ArrowUp");
  assert.equal(await input.inputValue(), "");
  await input.fill("south");
  await input.press("Enter");
  await until(() => received.includes("south\r\n"));
  assert.deepEqual(JSON.parse(fs.readFileSync(history,"utf8")).lines, ["north"]);
  console.log("Destination confirmation, cancellation and history separation passed");
} finally {
  child?.kill();
  peer?.destroy();
  next?.destroy();
  first.close();
  second.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
