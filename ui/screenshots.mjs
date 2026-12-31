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

const lua = `
registerAnonymousEventHandler("sysConnectionEvent", function() centerview(1) end)
setBorderTop(104)
setBorderBottom(44)
setBorderRight(330)
Geyser.Mapper:new({name="map", x=-326, y=104, width=326, height=-44})
local chat = Geyser.MiniConsole:new({name="chat", x=0, y=0, width="100%", height=100, fontSize=11, color="#0d1a24"})
chat:cecho("<gold>Chat\\n")
chat:cecho("<cyan>Mira tells you: <white>Meet me at the ferry landing.\\n")
chat:cecho("<green>[Newbie] Tam: <white>How do I open the bell tower?\\n")
chat:cecho("<green>[Newbie] Orla: <white>Ask the chandler for the key.\\n")
local function gauge(name, x, colour, now, max)
  local g = Geyser.Gauge:new({name=name, x=x, y=-38, width="31%", height=30})
  g:setColor(colour)
  g:setValue(now, max, "<center><b>"..name.." "..now.." / "..max.."</b></center>")
end
registerAnonymousEventHandler("gmcp.Char.Vitals", function()
  local v = gmcp.Char.Vitals
  gauge("Health", "1%", "#a8323e", v.hp, v.maxhp)
  gauge("Mana", "34%", "#2f5fb3", v.mp, v.maxmp)
  gauge("Stamina", "67%", "#2f8a5b", v.st, v.maxst)
end)`;

const story = [
  "\x1b[1;36mHarbour Gate\x1b[0m",
  "Salt wind blows through the open gate. Carts stand in line along the wall,",
  "and a lamplighter is working his way down the street to the east.",
  "\x1b[32mExits: north, east, south, west.\x1b[0m",
  "\x1b[33mA gull watches you from the railing.\x1b[0m",
  "",
  "The lamplighter nods to you.",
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
    socket.write(story.join("\r\n") + "\r\n> ");
  }, 1500);
});
try {
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  fs.writeFileSync(path.join(home, "harbour.xml"), xml);
  fs.writeFileSync(path.join(home, "harbour.lua"), lua);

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
  await picture("desktop", [...map, "--script", path.join(home, "harbour.lua")]);
  await picture("walk", map, async (page) => {
    await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
    await page.fill("#room-query", "Orchard");
    await page.press("#room-query", "Enter");
    await page.locator("#search-results button").first().click();
    await page.locator("#walk").waitFor();
  });
  plain = true;
  await picture("console", [], null, "The deckhand says", { width: 1000, height: 500 });

  const page = await browser.newPage({ viewport: { width: 880, height: 710 }, colorScheme: "dark" });
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "userAgent", { value: "Windows NT 10.0" });
    window.__TAURI_INTERNALS__ = { invoke: async (name) => ({
      profiles: [], encodings: [], sessions: {}, listed_games: [{ id: "harbour", name: "Harbour", language: "English" }], saved_login: { supported: true, name: null }, profile_opened: false,
    })[name] ?? null };
  });
  await page.goto(new URL("../desktop/launcher/index.html", import.meta.url).href);
  await page.waitForSelector("#name:focus");
  await page.fill("#name", "My game");
  await page.fill("#host", "game.example");
  await page.fill("#port", "4000");
  await pause(500);
  await page.screenshot({ path: path.join(output, "launcher.png") });
} finally {
  for (const child of children) child.kill();
  server.close();
  await browser.close();
  fs.rmSync(home, { recursive: true, force: true });
}
