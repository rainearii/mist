// Redraw the pictures in docs/ with an invented game.
// Build the Rust binary first and set CHROMIUM, as for the browser tests:
//   node ui/screenshots.mjs OUTPUT_DIRECTORY
import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";

const output = process.argv[2];
if (!output) throw Error("Name the output directory");
fs.mkdirSync(output, { recursive: true });

const rooms = [
  [1, "Harbour Gate", 0, 0], [2, "Lamp Street", 1, 0], [3, "Fish Market", 2, 0], [4, "Net Loft", 2, 1],
  [5, "Harbour Square", 0, 1], [6, "Chandler", -1, 1], [7, "Bell Tower", 0, 2], [8, "Garden Steps", 1, 2],
  [9, "Orchard", 2, 2], [10, "West Quay", -1, 0], [11, "Pier", -1, -1], [12, "Ferry Landing", -1, -2],
  [13, "Boat Sheds", 0, -1], [14, "Ropewalk", 1, -1],
];
const links = [
  [1, 2, "east"], [2, 3, "east"], [3, 4, "north"], [1, 5, "north"], [6, 5, "east"], [5, 7, "north"],
  [7, 8, "east"], [8, 9, "east"], [4, 9, "north"], [10, 1, "east"], [11, 10, "north"], [12, 11, "north"],
  [13, 1, "north"], [13, 14, "east"],
];
const back = { north: "south", east: "west" };
const exits = (id) => links.flatMap(([a, b, way]) => a === id ? [[way, b]] : b === id ? [[back[way], a]] : []);
const xml = `<map><areas><area id="1" name="Harbour"/></areas><rooms>${rooms.map(([id, title, x, y]) =>
  `<room id="${id}" area="1" title="${title}"><coord x="${x}" y="${y}" z="0"/>${exits(id).map(([way, to]) =>
    `<exit direction="${way}" target="${to}"/>`).join("")}</room>`).join("")}</rooms></map>`;

const prompt = (hp, mana) => `\x1b[1;32m${hp}hp\x1b[0m \x1b[1;34m${mana}m\x1b[0m >`;
const story = [
  prompt(350, 120) + " look",
  "\x1b[1;36mPier\x1b[0m",
  "Nets hang from every post and drip on the planks. A grey cat",
  "watches you from a barrel and does not blink.",
  "\x1b[32mExits: north, south.\x1b[0m",
  "\x1b[33mAn old netmaker is here, mending a net.\x1b[0m",
  "",
  prompt(350, 120) + " ask netmaker about rats",
  "\x1b[36mThe netmaker says, 'Big ones, up on the quay. Mind your ankles.'\x1b[0m",
  "",
  prompt(350, 120) + " north",
  "\x1b[1;36mWest Quay\x1b[0m",
  "Crates of salted cod are stacked higher than your head, and",
  "something is moving behind them.",
  "\x1b[32mExits: east, south.\x1b[0m",
  "\x1b[33mA wharf rat the size of a dog is here, chewing on a rope.\x1b[0m",
  "",
  prompt(350, 120) + " kill rat",
  "You swing your cutlass and \x1b[1;31mcut\x1b[0m a wharf rat.",
  "A wharf rat \x1b[1;31mbites\x1b[0m your leg. Ouch!",
  "You mutter a word and \x1b[1;35mblue sparks\x1b[0m jump from your hand.",
  "A wharf rat is \x1b[1;31mbadly burned\x1b[0m.",
  "A wharf rat \x1b[1;31mclaws\x1b[0m you.",
  "You \x1b[1;31mskewer\x1b[0m a wharf rat. It squeals and lies still.",
  "\x1b[1;33mYou gain 145 experience.\x1b[0m",
  "",
  prompt(286, 85) + " get all from corpse",
  "You take 12 copper coins and a chewed brass key.",
  "",
  prompt(286, 85) + " east",
  "\x1b[1;36mHarbour Gate\x1b[0m",
  "Salt wind blows through the open gate. Carts stand in line",
  "along the wall, and a lamplighter works his way east.",
  "\x1b[32mExits: north, east, south, west.\x1b[0m",
  "\x1b[33mA gate guard leans on his spear.\x1b[0m",
  "\x1b[33mOrla the Tidewalker is here.\x1b[0m",
  "",
  "Orla waves at you.",
  "\x1b[35mA bell rings twice from the tower.\x1b[0m",
  "",
];
const pier = [
  "Welcome back to the harbour!",
  "",
  "\x1b[1;36mThe North Pier\x1b[0m",
  "The last of the fishing boats has come in for the night. A deckhand",
  "ties a knot in a heavy rope, then jumps down onto the pier.",
  "\x1b[1;33mA brass lantern\x1b[0m swings above the steps.",
  "\x1b[1;32mExits: south, west, down\x1b[0m",
  "",
  "> look lantern",
  "A single blue flame flickers behind the glass.",
  "",
  "\x1b[36mThe deckhand says, 'Watch your step. The tide is rising.'\x1b[0m",
  "",
];
const gmcp = (text) => Buffer.concat([Buffer.from([255, 250, 201]), Buffer.from(text), Buffer.from([255, 240])]);
const newbie = (who, words) => ["newbie", who, `\x1b[1;32m[Newbie] ${who}:\x1b[0m ${words}`];
const gossip = (who, words) => ["gossip", who, `\x1b[1;33m[Gossip] ${who}:\x1b[0m ${words}`];
const tell = (who, words) => ["tell", who, `\x1b[1;36m${who} tells you:\x1b[0m ${words}`];
const chat = [
  gossip("Wick", "evening all"),
  gossip("Sable", "hey wick"),
  tell("Mira", "you around later?"),
  gossip("Wick", "did they move the smith? cant find him"),
  gossip("Sable", "he drinks at the Gull after dark"),
  gossip("Wick", "of course he does"),
  gossip("Bram", "anyone selling a lantern? mine fell in the harbour"),
  gossip("Sable", "how"),
  gossip("Bram", "dont ask"),
  gossip("Wick", "lol"),
  newbie("Tam", "hi, how do i get into the bell tower? door is locked"),
  newbie("Orla", "chandler has the key. or kill rats on the quay, sometimes they drop one"),
  newbie("Tam", "the RATS have the key??"),
  newbie("Orla", "we dont question it"),
  tell("Mira", "you still on for the lighthouse?"),
  gossip("Sable", "ferry is back up btw"),
  gossip("Bram", "finally"),
  tell("Mira", "meet at the ferry landing, ill bring potions"),
  newbie("Tam", "got it! ty Orla"),
  newbie("Orla", "np :)"),
  gossip("Wick", "grats Tam"),
  gossip("Bram", "still need a lantern"),
  gossip("Sable", "theres one behind the bar at the Gull"),
  gossip("Bram", "how much"),
  gossip("Sable", "ask nicely"),
  tell("Mira", "ok im at the landing, no rush"),
];
const vitals = { hp: 286, maxhp: 350, mp: 85, maxmp: 120, st: 140, maxst: 160 };

const home = fs.mkdtempSync(path.join(os.tmpdir(), "mist-pictures-"));
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const children = [];
let plain = false;
const server = net.createServer((socket) => {
  socket.on("error", () => {});
  if (plain) return socket.write(pier.join("\r\n") + "\r\n> ");
  socket.write(Buffer.from([255, 251, 201]));
  setTimeout(() => {
    socket.write(gmcp("Char.Vitals " + JSON.stringify(vitals)));
    socket.write(story.join("\r\n") + "\r\n" + prompt(286, 85) + " ");
    for (const [channel, talker, text] of chat)
      socket.write(gmcp((channel === "tell" ? "Comm.Tell " : "Comm.Channel.Text ") + JSON.stringify({ channel, talker, text })));
  }, 1500);
});
try {
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  fs.writeFileSync(path.join(home, "harbour.xml"), xml);

  async function picture(name, args, act, seen = "A bell rings twice", viewport = { width: 1152, height: 800 }) {
    const child = spawn(
      process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client"),
      ["127.0.0.1", String(server.address().port), "--web", "--home", path.join(home, name), "--profile", "Harbour", ...args],
      { stdio: ["ignore", "ignore", "pipe"] });
    children.push(child);
    let diagnostics = "";
    child.stderr.on("data", (bytes) => (diagnostics += bytes));
    let address;
    for (let i = 0; i < 200 && !(address = /Console: (http\S+)/.exec(diagnostics)?.[1]); i++) await pause(50);
    if (!address) throw Error("The client did not start:\n" + diagnostics);
    const page = await browser.newPage({ viewport, colorScheme: "dark" });
    await page.goto(address);
    await page.getByText(seen).first().waitFor();
    await act?.(page);
    await pause(1000);
    await page.screenshot({ path: path.join(output, name + ".png") });
  }
  const map = ["--map", path.join(home, "harbour.xml"), "--room", "1"];
  await picture("desktop", map, async (page) => {
    await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
  }, "A bell rings twice", { width: 1400, height: 1000 });
  await picture("walk", map, async (page) => {
    await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
    await page.fill("#room-query", "Orchard");
    await page.press("#room-query", "Enter");
    await page.locator("#search-results button").first().click();
    await page.locator("#walk").waitFor();
  }, "A bell rings twice", { width: 1400, height: 1000 });
  plain = true;
  await picture("console", [], null, "The deckhand says", { width: 1000, height: 500 });

  // The games in games/.
  const listed = fs.readdirSync(new URL("../games/", import.meta.url), { withFileTypes: true }).filter((entry) => entry.isDirectory())
    .map(({ name: id }) => ({ id, badge: true, ...JSON.parse(fs.readFileSync(new URL(`../games/${id}/game.json`, import.meta.url))) }));
  const badges = Object.fromEntries(listed.map(({ id }) => [id, [...fs.readFileSync(new URL(`../games/${id}/badge.png`, import.meta.url))]]));
  const page = await browser.newPage({ viewport: { width: 880, height: 710 }, colorScheme: "dark" });
  await page.addInitScript(({ listed, badges }) => {
    Object.defineProperty(navigator, "userAgent", { value: "Windows NT 10.0" });
    window.__TAURI_INTERNALS__ = { invoke: async (name, args) => name === "listed_badge" ? new Uint8Array(badges[args.id]).buffer : ({
      profiles: [], encodings: [], sessions: {}, listed_games: listed, saved_login: { supported: true, name: null }, profile_opened: false,
    })[name] ?? null };
  }, { listed, badges });
  await page.goto(new URL("../desktop/launcher/index.html", import.meta.url).href);
  await page.waitForSelector("#name:focus");
  await page.fill("#name", "My game");
  await page.fill("#host", "game.example");
  await page.fill("#port", "4000");
  await pause(500);
  await page.screenshot({ path: path.join(output, "launcher.png") });
  await page.getByRole("tab", { name: "Find games" }).click();
  await page.getByText("Procedural Realms").first().click();
  await page.getByText("Loading more games").waitFor({ state: "hidden" });
  await pause(1000);
  await page.screenshot({ path: path.join(output, "find-games.png") });
} finally {
  for (const child of children) child.kill();
  server.close();
  await browser.close();
  fs.rmSync(home, { recursive: true, force: true });
}
