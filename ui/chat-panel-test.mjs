// The built-in chat panel: opens with a game's chat, follows the console's colours and steps aside for scripts.
// Build the Rust binary first. Set CHROMIUM to a local executable, SHOTS to a folder to keep screenshots.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

async function until(predicate, what) {
  for (let i = 0; i < 160; i++) {
    if (await predicate()) return;
    await pause(50);
  }
  throw Error("Timed out: " + what);
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-chat-"));
const server = net.createServer();
let child;
try {
  const script = path.join(home, "chat.lua");
  fs.writeFileSync(script, `
    registerAnonymousEventHandler("mistChatMessage",function(_,line)
      if line.message=="secret" then line.hide=true end
      if line.channel=="guild" then line.tab="Guild" end
    end)
    tempExactMatchTrigger("take over",function()
      mine=registerAnonymousEventHandler("gmcp.Comm.Channel.Text",function() end) end)
    tempExactMatchTrigger("give back",function() killAnonymousEventHandler(mine) end)
    tempExactMatchTrigger("switch off",function() setConfig("mistChatPanel",false) end)
    tempExactMatchTrigger("switch on",function() setConfig("mistChatPanel",true) end)
    tempExactMatchTrigger("add",function() assert(mistChatAdd({text="From a script",tab="Mine"})) end)
  `);
  let socket, received = "", diagnostics = "";
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => received += bytes.toString("latin1"));
    peer.write(Buffer.from([255, 251, 201]));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const start = async () => {
    socket = undefined;
    received = diagnostics = "";
    child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
      { stdio: ["ignore", "ignore", "pipe"] });
    child.stderr.on("data", bytes => diagnostics += bytes.toString());
    await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics), "the client");
  };
  await start();
  const page = await browser.newPage({ viewport: { width: 1180, height: 760 }, colorScheme: "dark" });
  const errors = [];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const gmcp = (name, body) => socket.write(Buffer.concat([Buffer.from([255, 250, 201]),
    Buffer.from(name + " " + JSON.stringify(body)), Buffer.from([255, 240])]));
  const chat = page.locator('#panels .userwindow[data-name="mist-chat"]');
  const rows = () => chat.locator(".miniconsole > div").allTextContents();
  const tabs = () => chat.locator(".chat-tabs button").allTextContents();
  const shot = async name => process.env.SHOTS && await page.screenshot({ path: path.join(process.env.SHOTS, name + ".png") });
  const has = text => until(async () => (await rows()).some(row => row.includes(text)), text);

  await until(() => received.includes("Core.Supports.Add"), "asking for chat");
  assert.equal(await chat.count(), 0, "nothing opens before the first line");
  socket.write("The harbour is quiet tonight.\r\nExits: north, east.\r\n");
  gmcp("Comm.Channel.Text", { channel: "newbie", talker: "Ada", text: "\u001b[1;32m[Newbie] Ada: hello\u001b[0m" });
  await chat.waitFor();
  await has("[Newbie] Ada: hello");
  assert(!await chat.locator(".chat-tabs").isVisible(), "one kind of chat needs no tabs");
  // Other games' spellings.
  gmcp("comm.channel", { chan: "gossip", msg: "Anyone for a raid?", player: "Bertil" });
  gmcp("COMM.TELL", { From: "Cy", Text: "psst" });
  gmcp("Comm.Channel.Text", { channel: "guild", talker: "Dot", text: "[Guild] Dot: meeting" });
  gmcp("Comm.Channel.Text", { channel: "gossip", talker: "Eve", text: "secret" });
  await has("meeting");
  assert.deepEqual((await tabs()).sort(), ["All", "Channels", "Guild", "Tells"]);
  const all = await rows();
  assert.equal(all.length, 4, JSON.stringify(all));
  assert(all.some(row => /gossip.*Bertil.*raid/.test(row)) && all.some(row => /Cy.*psst/.test(row)), JSON.stringify(all));
  assert(!all.some(row => row.includes("secret")), "a script hides a line");

  // A tab shows its own lines and the others mark what is new.
  const tab = name => chat.locator(`.chat-tabs button[data-tab="${name}"]`);
  await tab("Tells").click();
  assert.equal((await rows()).length, 1);
  gmcp("Comm.Channel.Text", { channel: "newbie", talker: "Ada", text: "[Newbie] Ada: again" });
  await until(() => tab("Channels").evaluate(button => button.classList.contains("unread")), "the unread mark");
  assert(!await tab("Guild").evaluate(button => button.classList.contains("unread")), "read under All");
  assert.equal((await rows()).length, 1);
  await tab("Tells").press("ArrowLeft");
  assert.equal(await tab("Channels").getAttribute("aria-selected"), "true");
  assert(!await tab("Channels").evaluate(button => button.classList.contains("unread")));
  await tab("").click();
  assert.equal((await rows()).length, 5);

  // Every colour of the frame is a grey, at most a little cool, and the text area is the console's.
  const looks = () => chat.evaluate(node => {
    const css = (part, name) => getComputedStyle(part)[name];
    const bar = node.querySelector(".panel-bar"), output = node.querySelector(".miniconsole"), log = document.querySelector("#log");
    const strip = node.querySelector(".chat-tabs"), pressed = strip.querySelector("[aria-selected=true]");
    return { frame: [css(bar, "backgroundColor"), css(bar, "color"), css(strip, "backgroundColor"), css(pressed, "backgroundColor"),
      ...[...bar.querySelectorAll("select,button")].flatMap(item => ["backgroundColor", "color", "borderTopColor"].map(name => css(item, name)))],
      text: css(output, "color"), back: css(node, "backgroundColor"), logText: css(log, "color"), logBack: css(log, "backgroundColor") };
  });
  await page.mouse.move(5, 5);
  const dark = await looks();
  for (const color of dark.frame) {
    const [r, g, b] = color.match(/[\d.]+/g).map(Number);
    assert(Math.max(r, g, b) - Math.min(r, g, b) <= 12, "a grey frame: " + color);
  }
  assert.equal(dark.text, dark.logText);
  assert.equal(dark.back, dark.logBack);
  await shot("chat-dark");
  await page.emulateMedia({ colorScheme: "light" });
  await until(async () => (await looks()).back === "rgb(255, 255, 255)", "the light theme");
  const light = await looks();
  assert.equal(light.text, light.logText);
  assert.notEqual(light.frame[0], dark.frame[0]);
  await shot("chat-light");
  await page.emulateMedia({ colorScheme: "dark" });

  // Following the end, and staying put while reading.
  for (let i = 0; i < 60; i++) gmcp("Comm.Channel.Text", { channel: "newbie", talker: "Ada", text: "[Newbie] Ada: line " + i });
  await has("line 59");
  const output = chat.locator(".miniconsole");
  const below = () => output.evaluate(node => node.scrollHeight - node.scrollTop - node.clientHeight);
  assert(await below() < 4, "follows the newest line");
  await output.evaluate(node => { node.scrollTop = 100; });
  gmcp("Comm.Channel.Text", { channel: "newbie", talker: "Ada", text: "[Newbie] Ada: while reading" });
  await has("while reading");
  assert(await output.evaluate(node => node.scrollTop) < 200, "does not jump while reading");
  await output.click({ button: "middle" });
  await until(async () => await below() < 4, "middle click");
  // A smaller or larger window keeps the newest line in view, but not while reading.
  for (const [width, height] of [[1180, 560], [1000, 420], [1180, 760]]) {
    const was = await output.evaluate(node => node.clientHeight);
    await page.setViewportSize({ width, height });
    await until(() => output.evaluate((node, was) => node.clientHeight !== was, was), "the new size");
    await until(async () => await below() < 4, "the newest line at " + width + "x" + height);
  }
  await output.evaluate(node => { node.scrollTop = 100; });
  await pause(100);
  await page.setViewportSize({ width: 1180, height: 600 });
  await pause(200);
  assert(await output.evaluate(node => node.scrollTop) < 200, "a new size does not jump while reading");
  await page.setViewportSize({ width: 1180, height: 760 });
  await output.click({ button: "middle" });
  await until(async () => await below() < 4, "middle click again");

  // Colours of its own.
  const preferences = async change => {
    await page.evaluate(() => document.querySelector("#display-open").click());
    await page.locator("#display").waitFor();
    await change();
    await page.evaluate(() => document.querySelector("#display-form").requestSubmit());
    await page.locator("#display").waitFor({ state: "hidden" });
  };
  await preferences(async () => {
    assert.equal(await page.locator("#display [name=chatPanel]").inputValue(), "auto");
    assert.equal(await page.locator("#display [name=chatBackground]").inputValue(), "#000000");
    await page.locator("#display [name=chatBackground]").fill("#203040");
  });
  await until(async () => (await looks()).back === "rgb(32, 48, 64)", "the chosen background");
  assert.equal((await looks()).logBack, "rgb(0, 0, 0)", "the console keeps its own");
  // Also in a window of its own, and floating.
  const dock = side => chat.locator(".panel-bar select").selectOption(side);
  await dock("floating");
  await chat.locator(".panel-scale").waitFor();
  const [popup] = await Promise.all([page.waitForEvent("popup"), dock("own")]);
  popup.on("pageerror", error => errors.push(error));
  const outside = popup.locator('#panels .userwindow[data-name="mist-chat"]');
  const color = (name, part = outside) => part.evaluate((node, name) => getComputedStyle(node)[name], name);
  await outside.waitFor();
  await until(async () => await color("backgroundColor") === "rgb(32, 48, 64)", "the chosen background in its own window");
  assert.equal(await color("color", outside.locator(".miniconsole")), dark.text);
  gmcp("Comm.Channel.Text", { channel: "newbie", talker: "Ada", text: "[Newbie] Ada: outside" });
  await until(async () => (await outside.locator(".miniconsole > div").allTextContents()).some(row => row.includes("outside")), "a line outside");
  await until(() => outside.locator(".miniconsole").evaluate(node => node.scrollHeight - node.scrollTop - node.clientHeight < 4), "following outside");
  await popup.setViewportSize({ width: 300, height: 300 });
  await until(() => outside.locator(".miniconsole").evaluate(node => node.clientHeight < 300 &&
    node.scrollHeight - node.scrollTop - node.clientHeight < 4), "the newest line in a smaller window");
  await preferences(() => page.locator("#display [name=chatForeground]").fill("#ffcc00"));
  await until(async () => await color("color", outside.locator(".miniconsole")) === "rgb(255, 204, 0)", "a color chosen while it is outside");
  await preferences(() => page.locator("#reset-chat-colors").click());
  await until(async () => await color("backgroundColor") === "rgb(0, 0, 0)", "the console's background in its own window");
  const base = () => popup.evaluate(() => document.querySelector("#panels").style.getPropertyValue("--console-base-0"));
  await page.emulateMedia({ colorScheme: "light" });
  await until(async () => await base() !== "", "the light palette outside");
  await page.emulateMedia({ colorScheme: "dark" });
  await until(async () => await base() === "", "the dark palette outside again");
  await outside.locator(".panel-bar select").selectOption("own");
  await chat.waitFor();
  await until(async () => (await looks()).back === "rgb(0, 0, 0)", "the console's background again");

  // A script that handles chat has it to itself.
  const hidden = () => chat.waitFor({ state: "hidden" });
  socket.write("take over\r\n");
  await hidden();
  socket.write("give back\r\n");
  await chat.waitFor();
  socket.write("switch off\r\n");
  await hidden();
  socket.write("switch on\r\n");
  await chat.waitFor();
  await preferences(() => page.locator("#display [name=chatPanel]").selectOption("off"));
  await hidden();
  await preferences(() => page.locator("#display [name=chatPanel]").selectOption("always"));
  await chat.waitFor();
  socket.write("take over\r\n");
  gmcp("Comm.Channel.Text", { channel: "newbie", talker: "Ada", text: "[Newbie] Ada: still here" });
  await has("still here");
  socket.write("add\r\n");
  await until(async () => (await tabs()).some(name => name === "Mine"), "a script's own tab");

  // Closed stays closed.
  await chat.locator(".panel-bar button").last().click();
  await hidden();
  gmcp("Comm.Channel.Text", { channel: "newbie", talker: "Ada", text: "[Newbie] Ada: closed" });
  await until(() => fs.existsSync(path.join(home, "chat-panel.json")), "the saved place");
  await pause(300);
  assert(!await chat.isVisible(), "a new line does not open a closed panel");
  const closed = once(child, "exit");
  child.kill();
  await closed;
  await start();
  await page.goto("about:blank");
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await until(() => received.includes("Core.Supports.Add"), "asking again");
  gmcp("Comm.Channel.Text", { channel: "newbie", talker: "Ada", text: "[Newbie] Ada: next day" });
  await until(() => page.evaluate(() => JSON.stringify(current ?? {}).includes("mist-chat")), "the closed panel in the list of windows");
  assert(!await chat.isVisible(), "closed also after a restart");
  assert.deepEqual(errors, []);
  console.log("PASS chat panel");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home, { recursive: true, force: true });
}
