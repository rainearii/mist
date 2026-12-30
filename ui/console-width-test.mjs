// A mini console that wraps by itself fills its width, whatever the width of the font's characters.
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

async function until(predicate, message) {
  for (let i = 0; i < 200; i++) {
    if (await predicate()) return;
    await pause(50);
  }
  throw Error(message);
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-console-width-"));
const server = net.createServer(), sizes = [8, 11, 12, 17];
let child;
try {
  // One console per font size in the main window, one in a user window. "Draw" comes after the page gave its sizes.
  const script = path.join(home, "width.lua");
  fs.writeFileSync(script, `
    all = {}
    for i, size in ipairs({${sizes}}) do
      all[i] = Geyser.MiniConsole:new({name="Text"..size,x=0,y=(i-1)*150,width=1200,height=140,autoWrap=true,scrollBar=true,fontSize=size})
    end
    dock = Geyser.UserWindow:new({name="Dock",docked=true,x=0,y=0,width=500,height=400})
    all[#all+1] = Geyser.MiniConsole:new({name="TextDock",x=0,y=0,width="100%",height="100%",autoWrap=true,scrollBar=true,fontSize=11},dock)
    tempExactMatchTrigger("Draw", function() for _, c in ipairs(all) do c:echo(string.rep("x",700).."\\n") end end)
  `);
  let socket, diagnostics = "";
  server.on("connection", peer => socket = peer);
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
    { stdio: ["ignore", "ignore", "pipe"] });
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics), "The client did not start");
  const page = await browser.newPage({ viewport: { width: 1900, height: 900 } });
  const errors = [];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.locator("[data-name=TextDock]").waitFor();
  await pause(1000);
  socket.write("Draw\r\n");
  for (const name of [...sizes, "Dock"]) {
    const box = page.locator(`[data-name=Text${name}]`);
    await until(async () => (await box.textContent()).includes("xxx"), "no text in " + name);
    // The widest line and one character of it. 15 pixels are for the scroll bar.
    const seen = await box.evaluate(node => {
      const walk = document.createTreeWalker(node, NodeFilter.SHOW_TEXT), range = document.createRange();
      let width = 0, columns = 0;
      for (let text; text = walk.nextNode();) {
        const count = text.data.trim().length;
        range.selectNodeContents(text);
        if (count > columns) { columns = count; width = range.getBoundingClientRect().width; }
      }
      return { width, columns, room: node.getBoundingClientRect().width - 15 };
    });
    const one = seen.width / seen.columns, label = `${name}: ${JSON.stringify(seen)}`;
    assert.ok(seen.width <= seen.room + .5, "cut off, " + label);
    assert.ok(seen.width > seen.room - one - 1, "dead space, " + label);
    console.log(label);
  }
  assert.deepEqual(errors, []);
  await quit(diagnostics);
  console.log("mini consoles fill their width: ok");
} finally {
  await browser.close();
  child?.kill();
  server.close();
  fs.rmSync(home, { recursive: true, force: true });
}
