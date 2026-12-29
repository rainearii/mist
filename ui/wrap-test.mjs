// Text fills a wide window, and the game is told the width it wraps at.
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

async function until(predicate, message) {
  for (let i = 0; i < 200; i++) {
    if (await predicate()) return;
    await pause(50);
  }
  throw Error(message);
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-wrap-"));
const server = net.createServer();
let child;
try {
  let socket, diagnostics = "", wire = Buffer.alloc(0);
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => wire = Buffer.concat([wire, bytes]));
    peer.write(Buffer.from([255, 253, 31])); // DO NAWS
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home],
    { stdio: ["ignore", "ignore", "pipe"] });
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics), "The client did not start");
  const told = () => {
    const at = wire.lastIndexOf(Buffer.from([255, 250, 31]));
    return at < 0 ? 0 : wire.readUInt16BE(at + 3);
  };
  const page = await browser.newPage({ viewport: { width: 1900, height: 800 } });
  const errors = [];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const log = page.locator("#log");

  // Send a rule as wide as the game was told, then one column wider.
  let count = 0;
  const draw = async cols => {
    const mark = "abcdefgh"[count++];
    socket.write(mark.repeat(cols) + "\r\n" + mark.repeat(cols) + "+\r\nend " + mark + "\r\n");
    await page.waitForFunction(m => document.querySelector("#log").textContent.includes("end " + m), mark);
    return log.evaluate((node, m) => {
      const rows = [...node.children].filter(row => row.textContent.startsWith(m));
      const range = document.createRange();
      return rows.map(row => {
        range.selectNodeContents(row);
        const lines = new Set([...range.getClientRects()].map(r => Math.round(r.top)));
        return { text: row.textContent.length, lines: lines.size,
          share: range.getBoundingClientRect().width / node.clientWidth };
      });
    }, mark);
  };
  const fills = async (cols, label) => {
    const rows = await draw(cols);
    assert.equal(rows.length, 2, label);
    for (const row of rows) {
      assert.equal(row.text, cols, label);
      assert.equal(row.lines, 1, label + ": the page broke a line again");
    }
    return rows[0].share;
  };

  await until(() => told() > 150, "The game was not told the window's width");
  const wide = told();
  assert.ok(await fills(wide, "wide window") > .97, "wide text left dead space");

  await page.setViewportSize({ width: 1100, height: 800 });
  await until(() => told() < wide, "The game was not told the smaller width");
  assert.ok(await fills(told(), "narrow window") > .95, "narrow text left dead space");
  await page.setViewportSize({ width: 1900, height: 800 });
  await until(() => told() === wide, "The game was not told the restored width");

  // Timestamps take columns from the text.
  await page.click("#foot-time");
  await until(() => told() === wide - 13, "The game was not told about the timestamps");
  socket.write("s".repeat(wide - 13) + "\r\nstamped\r\n");
  await page.waitForFunction(() => document.querySelector("#log").textContent.includes("stamped"));
  const stamped = await log.evaluate(node => {
    const row = [...node.children].find(r => r.textContent.endsWith("sss"));
    return { text: row.textContent.length, height: row.getBoundingClientRect().height,
      one: parseFloat(getComputedStyle(node).lineHeight) };
  });
  assert.equal(stamped.text, wide);
  assert.ok(stamped.height < stamped.one * 1.5, "a stamped line broke");
  await page.click("#foot-time");
  await until(() => told() === wide, "The game was not told the timestamps are off");
  // Preferences refuses an edit made from an older state, so let the page catch up.
  await page.waitForSelector('#foot-time[aria-pressed="false"]');

  // A chosen width above the old limit of 100.
  await page.click("#options-menu summary");
  await page.click("#display-open");
  await page.click("#pref-main");
  await page.fill("#display [name=columns]", "150");
  await page.click("#display-apply");
  await until(() => told() === 150, "The game was not told the chosen width");
  // The dialog closes by itself, sometimes just after the game is told.
  await page.locator("#display").waitFor({ state: "hidden" });
  await fills(150, "chosen width");
  assert.deepEqual(errors, []);
  console.log("Text wraps at the window or the chosen width, and the game is told");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home, { recursive: true });
}
