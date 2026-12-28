// One character open in two pages of different sizes: windows fit in the page in use.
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
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-pages-"));
const script = path.join(home, "windows.lua");
fs.writeFileSync(script, `
chat = Geyser.UserWindow:new{name="chat",titleText="Chat",docked=true,dockPosition="right"}
Geyser.MiniConsole:new({name="text",x=0,y=0,width="100%",height="100%"},chat):echo("hello")`);
let game;
const server = net.createServer(peer => { game = peer; peer.on("error", () => {}); peer.write("hello\r\n"); });
server.listen(0, "127.0.0.1");
await once(server, "listening");
let log = "";
const child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
  { stdio: ["ignore", "ignore", "pipe"] });
child.stderr.on("data", bytes => log += bytes);

async function until(predicate, what) {
  for (const end = performance.now() + 5000; performance.now() < end; await pause(50)) if (await predicate()) return;
  throw Error("Timed out waiting for " + what + ": " + JSON.stringify(await predicate.seen?.()));
}
let sent = 0;
async function open(width, height) {
  const page = await browser.newPage({ viewport: { width, height } });
  page.on("request", request => { if (/"type":"(window|resize)"/.test(request.postData() ?? "")) sent++; });
  await page.goto(log.match(/Console: (http:\S+)/)[1]);
  await page.locator('[data-name="text"]').waitFor();
  return page;
}
const seen = page => page.evaluate(() => {
  const box = name => document.querySelector(`[data-name="${name}"]`).getBoundingClientRect();
  const chat = box("chat"), text = box("text");
  return { page: [innerWidth, innerHeight], chat: [chat.width, chat.height], text: [text.width, text.height],
    over: [text.right - chat.right, text.bottom - chat.bottom] };
});
const fits = (page, what) => {
  const check = async () => { const { over } = await seen(page); return over.every(n => Math.abs(n) < 1); };
  check.seen = () => seen(page);
  return until(check, what);
};
try {
  await until(() => /Console: .*#[0-9a-f]{64}/.test(log), "the client");
  const small = await open(700, 600);
  const alone = (await seen(small)).chat;
  await fits(small, "the small page");
  const large = await open(1500, 900);
  await fits(large, "the large page after it opened");
  // Used without a change of its own size: by mouse, then by keyboard.
  await small.click("#line");
  await fits(small, "the small page after a click");
  await pause(300);
  assert.deepEqual((await seen(small)).chat, alone);
  await large.keyboard.press("a");
  await fits(large, "the large page after a key");
  // The other page is only looked at. It does not take the size back.
  await pause(500);
  const before = sent;
  await large.keyboard.type("hello");
  await pause(700);
  assert.equal(sent, before, "a size was sent while nothing changed");
  await fits(large, "the large page while it is in use");
  // A divider moves in both pages. That does not hand the layout to the other one.
  await large.getByRole("separator", { name: "Resize right windows" }).press("ArrowLeft");
  await until(async () => (await seen(small)).chat[0] === 370 && (await seen(large)).chat[0] === 370, "the divider in both pages");
  await pause(500);
  await fits(large, "the large page after its divider moved");
  await small.click("#line");
  await fits(small, "the small page again");
  // A size report that fails is sent again, also when the game goes on with the old size.
  let failing = true, failed = 0;
  await small.route("**/input", route => {
    if (!failing || !/"type":"resize"/.test(route.request().postData() ?? "")) return route.continue();
    failed++;
    return route.fulfill({ status: 503, body: "" });
  });
  await small.setViewportSize({ width: 900, height: 700 });
  await until(() => failed > 0, "the failed report");
  game.write("more\r\n");
  await small.getByText("more", { exact: true }).first().waitFor();
  failing = false;
  const sizes = [];
  small.on("response", async response => {
    if (!response.url().endsWith("/state")) return;
    const { windowSize } = await response.json().catch(() => ({}));
    if (windowSize) sizes.push(windowSize);
  });
  const retried = async () => {
    const surface = await small.locator("#surface").evaluate(({ clientWidth, clientHeight }) => [clientWidth, clientHeight]);
    return sizes.at(-1)?.join() === surface.join();
  };
  retried.seen = () => sizes.at(-1);
  const ticks = setInterval(() => game.write("more\r\n"), 200);
  await until(retried, "the size after a failed report").finally(() => clearInterval(ticks));
  await small.close();
  await large.click("#line");
  await fits(large, "the large page after the other one closed");
  console.log("Windows fit in the page in use");
} finally {
  child.kill();
  await browser.close();
  server.close();
  fs.rmSync(home, { recursive: true, force: true });
}
