// Opt-in checks for the real TsunamiMapper archive against a scripted loopback game.
// TSUNAMI_MAPPER_PACKAGE   a trusted TsunamiMapper.mpackage
import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";

const archive = process.env.TSUNAMI_MAPPER_PACKAGE;
if (!archive) {
  console.log("Skipping TsunamiMapper. Set TSUNAMI_MAPPER_PACKAGE.");
  process.exit(0);
}
const binary = path.resolve(process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client"));
const root = fs.mkdtempSync(path.join(os.tmpdir(), "mist-mapper-"));
const home = path.join(root, "profile");
fs.mkdirSync(home);
const timeout = 25000;
const running = new Set();

async function until(check, message) {
  for (let i = 0; i < timeout / 50; i++) {
    const value = await check();
    if (value) return value;
    await pause(50);
  }
  throw Error(message);
}

const GMCP = 201;
function gmcp(name, data) {
  const body = Buffer.from(name + " " + JSON.stringify(data));
  return Buffer.concat([Buffer.from([255, 250, GMCP]), body, Buffer.from([255, 240])]);
}

// Two areas joined by the road from 102 to 201. The gate north of 102 is closed.
const world = {
  101: { areaid: "Town", x: 0, y: 0, z: 0, exit_ids: { east: 102 } },
  102: { areaid: "Town", x: 1, y: 0, z: 0, exit_ids: { west: 101, east: 201, north: 103 } },
  103: { areaid: "Town", x: 1, y: 1, z: 0, exit_ids: { south: 102 } },
  201: { areaid: "Hills", x: 2, y: 0, z: 0, exit_ids: { west: 102, north: 202 } },
  202: { areaid: "Hills", x: 2, y: 1, z: 0, exit_ids: { south: 201, north: 203 } },
  203: { areaid: "Hills", x: 2, y: 2, z: 0, exit_ids: { south: 202 } },
};
const long = { n: "north", e: "east", s: "south", w: "west" };
// The game sends these on request. The others are learned by walking.
const explored = [101, 102, 103, 201];
const game = { at: 101, closed: true, commands: [], syncs: [], refused: 0, socket: null };
game.room = () => game.socket.write(gmcp("room", { id: game.at, ...world[game.at] }));
function command(line) {
  if (!line) return;
  game.commands.push(line);
  const to = world[game.at].exit_ids[long[line]];
  if (!to || (game.closed && game.at === 102 && line === "n")) {
    // The game answers a refusal with text and sends the same room again.
    game.refused++;
    game.socket.write("The gate is closed.\r\n");
  } else {
    game.at = to;
    game.socket.write("You walk.\r\n");
  }
  game.room();
}
function message(text) {
  if (!text.startsWith("Map.Sync ")) return;
  const { map } = JSON.parse(text.slice(9));
  game.syncs.push(map);
  // Only a map the game has not filled yet gets the rooms.
  const first = game.syncs.length === 1;
  const rooms = first ? explored.map(id => {
    const { areaid, x, y, z, exit_ids } = world[id];
    return [id, areaid, x, y, z, exit_ids, {}, ["hills"]];
  }) : [];
  game.socket.write(gmcp("Map.Begin", { map, scope: "character", full: first ? 1 : 0, total: explored.length }));
  if (first) for (const room of rooms) game.socket.write(gmcp("Map.Rooms", { map, rooms: [room] }));
  game.socket.write(gmcp("Map.End", { map, sent: rooms.length }));
}
const server = net.createServer(socket => {
  game.socket = socket;
  let data = "";
  socket.on("error", () => {});
  socket.on("data", bytes => {
    data += bytes.toString("latin1");
    // Telnet negotiation, GMCP and typed lines, each once it is complete.
    for (;;) {
      if (data[0] === "\xff") {
        if (data[1] === "\xfa") {
          const end = data.indexOf("\xff\xf0");
          if (end < 0) return;
          if (data.charCodeAt(2) === GMCP) message(data.slice(3, end));
          data = data.slice(end + 2);
        } else {
          if (data.length < 3) return;
          if (data.startsWith("\xff\xfd\xc9")) game.room();
          data = data.slice(3);
        }
      } else {
        const end = data.indexOf("\r\n");
        const next = data.indexOf("\xff");
        if (end < 0 || (next >= 0 && next < end)) {
          if (next < 0) return;
          data = data.slice(next);
        } else {
          command(data.slice(0, end));
          data = data.slice(end + 2);
        }
      }
    }
  });
  socket.write(Buffer.from([255, 251, GMCP]));
});
server.listen(0, "127.0.0.1");
await once(server, "listening");

// Reports the map as scripts see it, by the ids the game uses.
const script = path.join(root, "state.lua");
fs.writeFileSync(script, `
  local out = getMudletHomeDir().."/state.json"
  local function name(id) return getRoomUserData(id, "tsunami.gmcp_id") end
  local function write()
    local rooms, ids = {}, {}
    for id in pairs(getRooms()) do
      local x, y, z = getRoomCoordinates(id)
      local exits = {}
      for dir, to in pairs(getRoomExits(id)) do exits[dir] = name(to) end
      rooms["r"..name(id)] = {area=getRoomAreaName(getRoomArea(id)), at=x..","..y..","..z, env=getRoomEnv(id), exits=exits}
      ids["r"..name(id)] = id
    end
    local here = getPlayerRoom()
    local f = io.open(out..".new", "w")
    f:write(yajl.to_string({rooms=rooms, ids=ids, here=here and name(here), map=getMapUserData("tsunami.map_id"),
      loaded=TsunamiMapper and TsunamiMapper.loaded})) f:close()
    -- On Windows a rename does not replace a file.
    if not os.rename(out..".new", out) then os.remove(out) os.rename(out..".new", out) end
    tempTimer(0.1, write)
  end
  write()
`);

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
async function client() {
  const file = path.join(home, "state.json");
  fs.rmSync(file, { force: true });
  const env = { ...process.env, HOME: home };
  for (const key of Object.keys(env)) if (key.startsWith("MUD_MCP_")) delete env[key];
  const child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--no-browser", "--home", home,
    "--script", script, "--package", archive], { cwd: home, env, stdio: ["ignore", "ignore", "pipe"] });
  running.add(child);
  const exited = once(child, "exit").then(([code]) => { running.delete(child); return code; });
  const run = { errors: "", pageErrors: [] };
  child.stderr.on("data", bytes => run.errors += bytes);
  const url = await until(() => {
    assert.equal(child.exitCode, null, run.errors);
    return run.errors.match(/Console: (\S+#[0-9a-f]{64})/)?.[1];
  }, "No console address");
  const page = run.page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  page.setDefaultTimeout(timeout);
  page.on("pageerror", error => run.pageErrors.push(String(error)));
  await page.goto(url);
  await page.locator("#line:enabled").waitFor();
  if (!await page.locator("#side").isVisible()) await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
  run.when = (check, message) => until(() => {
    try { const s = JSON.parse(fs.readFileSync(file, "utf8")); return check(s) && s; } catch { return; }
  }, message);
  // The page itself must show the room, not only the script.
  run.shows = (room, area) => page.waitForFunction(([room, area]) => {
    const map = current?.map;
    return map?.area === area && map.rooms.some(r => r.current && r.name === "[" + room + "]");
  }, [String(room), area]);
  run.type = async text => { await page.fill("#line", text); await page.press("#line", "Enter"); };
  run.plan = async (to, steps) => {
    const { ids } = await run.when(s => s.ids["r" + to], "Room " + to + " is not on the map");
    await page.fill("#destination", String(ids["r" + to]));
    await page.click("#preview");
    await page.waitForFunction(() => current?.walk?.status === "preview");
    assert.deepEqual(await page.evaluate(() => current.walk.directions), steps);
  };
  run.walk = () => page.evaluate(() => current.walk);
  run.arrived = () => page.waitForFunction(() => current?.walk?.status === "arrived");
  run.kill = async () => { child.kill("SIGKILL"); await page.close(); await exited; };
  run.quit = async () => {
    await page.evaluate(() => post({ type: "quit" }));
    assert.equal(await exited, 0);
    await page.close();
  };
  run.clean = () => {
    assert.deepEqual(run.pageErrors, []);
    assert.ok(!/Lua:/.test(run.errors), run.errors);
  };
  return run;
}

try {
  // The map arrives from the game, and a route crosses into the next area.
  let run = await client();
  await run.shows(101, "Town");
  let state = await run.when(s => s.loaded && Object.keys(s.rooms).length === 4, "The map did not arrive");
  assert.deepEqual(state.rooms.r102, { area: "Town", at: "1,0,0", env: 274, exits: { west: "101", east: "201", north: "103" } });
  assert.deepEqual(game.commands, []);
  await run.plan(201, ["e", "e"]);
  assert.deepEqual(game.commands, [], "A preview must send nothing");
  await run.page.click("#walk");
  await run.arrived();
  assert.deepEqual(game.commands, ["e", "e"]);
  await run.shows(201, "Hills");

  // A room the game did not send is learned by entering it.
  await run.type("n");
  await run.shows(202, "Hills");
  state = await run.when(s => s.rooms.r202 && s.here === "202", "The new room is missing");
  assert.equal(state.rooms.r202.area, "Hills");
  assert.equal(state.rooms.r202.at, "2,1,0");
  assert.equal(state.rooms.r201.exits.north, "202");

  // The game refuses the last step: sent once, never repeated, and the player stays.
  game.commands = [];
  await run.plan(103, ["s", "w", "n"]);
  await run.page.click("#walk");
  await until(() => game.refused === 1, "The walk did not reach the gate");
  await run.shows(102, "Town");
  assert.equal((await run.walk()).status, "walking");
  await run.page.waitForFunction(() => current?.walk?.status === "stopped");
  const stopped = await run.walk();
  assert.equal(stopped.completed, 2);
  assert.match(await run.page.innerText("#route-status"), /Timed out waiting for the mapper to confirm movement\./);
  assert.deepEqual(game.commands, ["s", "w", "n"]);
  await run.shows(102, "Town");
  // A late confirmation moves the player but does not resume the walk.
  game.closed = false;
  game.at = 103;
  game.room();
  await run.shows(103, "Town");
  assert.equal((await run.walk()).status, "stopped");
  assert.deepEqual(game.commands, ["s", "w", "n"]);

  // The client is killed. What was learned by walking must survive.
  const saved = path.join(home, "map/autosave.dat");
  await until(() => fs.existsSync(saved) && fs.readFileSync(saved).includes(Buffer.from("[202]", "utf16le").swap16()),
    "The learned room was not saved");
  const before = await run.when(s => s.here === "103", "The player is not at the gate");
  run.clean();
  await run.kill();

  run = await client();
  await run.shows(103, "Town");
  state = await run.when(s => s.loaded && s.here === "103", "The map was not restored");
  assert.deepEqual(state.rooms, before.rooms);
  assert.deepEqual(state.ids, before.ids);
  assert.equal(state.map, before.map);
  await until(() => game.syncs.length === 2, "No request for the map after the restart");
  assert.equal(game.syncs[1], game.syncs[0], "The restored map must keep its id");

  // The restored map still routes across both areas, and a clean exit saves at once.
  game.commands = [];
  await run.plan(202, ["s", "e", "n"]);
  await run.page.click("#walk");
  await run.arrived();
  assert.deepEqual(game.commands, ["s", "e", "n"]);
  await run.type("n");
  await run.shows(203, "Hills");
  const last = await run.when(s => s.here === "203", "The last room is missing");
  assert.equal(Object.keys(last.rooms).length, 6);
  run.clean();
  await run.quit();

  run = await client();
  await run.shows(203, "Hills");
  state = await run.when(s => s.loaded && s.here === "203", "The map was not restored after a clean exit");
  assert.deepEqual(state.rooms, last.rooms);
  assert.deepEqual(state.ids, last.ids);
  assert.equal(state.map, before.map);
  run.clean();
  await run.quit();
  console.log("TsunamiMapper area change, refused step, kill, restart and clean exit checks passed");
} finally {
  for (const child of running) child.kill("SIGKILL");
  await browser.close();
  game.socket?.destroy();
  server.close();
  fs.rmSync(root, { recursive: true, force: true });
}
