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
    if (await predicate()) return;
    await pause(50);
  }
  throw Error("Timed out waiting for loopback client");
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });

async function play(options, check) {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-emoji-"));
  const server = net.createServer();
  let child, socket, diagnostics = "", received = Buffer.alloc(0);
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => received = Buffer.concat([received, bytes]));
    peer.on("error", () => {});
  });
  try {
    const script = path.join(home, "keys.lua");
    // A game key that would fire if typing in the picker reached the game.
    fs.writeFileSync(script, `tempKey(mudlet.key.Down, function() send("key leaked") end)`);
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script, ...options],
      { stdio: ["ignore", "ignore", "pipe"] });
    child.stderr.on("data", bytes => diagnostics += bytes.toString());
    await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
    const page = await browser.newPage({ viewport: { width: 1180, height: 760 } });
    const errors = [];
    page.on("pageerror", error => errors.push(error));
    page.setDefaultTimeout(5000);
    await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
    socket.write("A quiet harbour.\r\n");
    await page.getByText("A quiet harbour.").first().waitFor();
    await until(() => page.locator("#line").isEnabled());
    await check({ page, line: page.locator("#line"), button: page.locator("#emoji-open"), panel: page.locator("#emoji-panel"),
      tell: bytes => socket.write(bytes), sent: () => received.toString("utf8") });
    assert.deepEqual(errors, []);
    await page.close();
  } finally {
    if (child && child.exitCode === null) { child.kill(); await once(child, "exit"); }
    socket?.destroy();
    server.close();
    fs.rmSync(home, { recursive: true, force: true });
  }
}

try {
  await play([], async ({ page, line, button, panel, tell, sent }) => {
    await button.waitFor();
    // Every entry is one emoji with words, listed once.
    const entries = await page.evaluate(() => EmojiPicker.entries());
    assert.ok(entries.length > 400);
    assert.equal(new Set(entries.map(entry => entry.text)).size, entries.length);
    for (const { text, words } of entries) {
      assert.equal([...new Intl.Segmenter().segment(text)].length, 1, words);
      assert.match(text, /^\p{RGI_Emoji}$/v, words);
      assert.match(words, /^[a-z0-9 ]+$/, text);
    }

    // It goes in at the cursor and is only typed, never sent by itself.
    await line.fill("say  done");
    await line.evaluate(input => input.setSelectionRange(4, 4));
    await button.click();
    await page.keyboard.type("dragon");
    await panel.getByRole("button", { name: "dragon", exact: true }).first().click();
    assert.match(await line.inputValue(), /^say (🐉|🐲) done$/u);
    assert.ok(await panel.isHidden());
    assert.ok(await line.evaluate(input => document.activeElement === input));
    assert.ok(!sent().includes("say"));
    await page.keyboard.press("Enter");
    await until(() => /say (🐉|🐲) done\r\n/u.test(sent()));

    // Menu keys such as the emergency stop still work from the search.
    await button.click();
    await page.evaluate(() => addEventListener("keydown", event => window.sawKey = event.key));
    await page.keyboard.press("F9");
    assert.equal(await page.evaluate(() => window.sawKey), "F9");
    await page.keyboard.press("Escape");

    // The last one picked leads Recent. Enter takes the first match; without a search it does nothing.
    await line.fill("");
    await button.click();
    assert.match(await panel.locator(".emoji-grid button").first().textContent(), /🐉|🐲/u);
    await page.keyboard.press("Enter");
    assert.ok(await panel.isVisible());
    const before = sent().length;
    await page.keyboard.type("sword");
    await page.keyboard.press("Enter");
    await pause(200);
    assert.equal(sent().length, before, "Enter in the search sent the line");
    assert.match(await line.inputValue(), /^(⚔\ufe0f|🗡\ufe0f)$/u);

    // Arrow keys move in the grid and do not reach the game's own keys. Escape goes back to the line.
    await button.click();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("ArrowRight");
    assert.ok(await panel.locator(".emoji-grid button").nth(1).evaluate(node => document.activeElement === node));
    await page.keyboard.press("ArrowUp");
    assert.equal(await page.evaluate(() => document.activeElement.id), "emoji-search");
    await page.keyboard.press("Escape");
    assert.ok(await panel.isHidden());
    assert.ok(await line.evaluate(input => document.activeElement === input));
    await pause(200);
    assert.ok(!sent().includes("key leaked"), "a key in the picker reached the game");
    await line.fill("");
    await page.keyboard.press("ArrowDown");
    await until(() => sent().includes("key leaked"));

    // Groups, no match, and a click elsewhere.
    await button.click();
    await panel.locator(".emoji-tabs button").nth(3).click();
    await panel.getByText("Food", { exact: true }).waitFor();
    await panel.locator("#emoji-search").fill("zzzz");
    await panel.getByText("No emoji found").waitFor();
    const box = await panel.boundingBox();
    assert.ok(box.x >= 0 && box.y >= 0 && box.x + box.width <= 1180 && box.y + box.height <= 760);
    await page.mouse.click(200, 300);
    assert.ok(await panel.isHidden());

    // Not on a narrow screen, and not without the Send button.
    await page.setViewportSize({ width: 400, height: 760 });
    await until(() => button.isHidden());
    await page.setViewportSize({ width: 1180, height: 760 });
    await button.waitFor();
    await page.evaluate(() => document.getElementById("send").hidden = true);
    assert.ok(await button.isHidden());
    await page.evaluate(() => document.getElementById("send").hidden = false);

    // A password prompt closes it and switches it off.
    await button.click();
    tell(Buffer.concat([Buffer.from("Password: "), Buffer.from([255, 251, 1])]));
    await until(() => panel.isHidden());
    assert.ok(await button.isDisabled());
    tell(Buffer.from([255, 252, 1]));
    await until(() => button.isEnabled());
  });

  // Hidden while the game's encoding has no emoji. The setting can change during play.
  await play(["--encoding", "ISO-8859-1"], async ({ button }) => {
    await pause(500);
    assert.ok(await button.isHidden());
  });
  await play(["--encoding", "GB18030"], async ({ page, line, button, sent }) => {
    await button.waitFor();
    await button.click();
    await page.keyboard.type("dragon");
    await page.keyboard.press("Enter");
    assert.ok(await line.inputValue());
    await page.keyboard.press("Enter");
    await until(() => sent().length > 0 && /\r\n$/.test(sent()));
    assert.ok(await page.getByText("cannot be represented").count() === 0);
  });
  console.log("emoji: ok");
} finally {
  await browser.close();
}
