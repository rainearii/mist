// Opt-in checks for a trusted TsunamiUI archive, using temporary profiles only.
// TSUNAMI_UI_PACKAGE   the archive under test
// TSUNAMI_UI_PREVIOUS  an older archive, for the interrupted update
// TSUNAMI_UI_ASSETS    a folder with its artwork archives. Nothing is downloaded.
import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";

const archive = process.env.TSUNAMI_UI_PACKAGE;
const previous = process.env.TSUNAMI_UI_PREVIOUS;
const assets = process.env.TSUNAMI_UI_ASSETS;
if (!archive || !previous || !assets) {
  console.log("Skipping TsunamiUI. Set TSUNAMI_UI_PACKAGE, TSUNAMI_UI_PREVIOUS and TSUNAMI_UI_ASSETS.");
  process.exit(0);
}
const binary = path.resolve(process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client"));
const root = fs.mkdtempSync(path.join(os.tmpdir(), "mist-tsunami-"));
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const timeout = 25000;
const index = JSON.parse(execFileSync("unzip", ["-p", archive, "asset-manifest.json"]));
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

/** One profile folder with its own game server. */
async function profile(name) {
  const home = path.join(root, name);
  fs.mkdirSync(home);
  const server = net.createServer();
  const game = { home, connections: 0, socket: null, received: "" };
  server.on("connection", socket => {
    game.connections++;
    game.socket = socket;
    socket.on("error", () => {});
    socket.on("data", bytes => game.received += bytes.toString("latin1"));
    socket.write(Buffer.from([255, 251, GMCP]));
    socket.write(gmcp("char.status", { name: "Example" }));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  game.port = server.address().port;
  game.vitals = (hp, sp) => {
    game.socket.write(gmcp("char.vitals", { hp, max_hp: 100, sp, max_sp: 100 }));
    game.socket.write("HP: " + hp + " SP: " + sp + "\r\n");
  };
  game.close = () => { server.close(); game.socket?.destroy(); };
  return game;
}

async function client(game, args, viewport = { width: 1920, height: 1000 }) {
  // The state file is the only way in: it reports what the package believes.
  const script = path.join(root, path.basename(game.home) + ".lua");
  fs.writeFileSync(script, `
    local out = getMudletHomeDir().."/state.json"
    local function state()
      local U, P = TacticalUI, TsunamiUI
      if not (U and P and P.loaded and U.freeLayout and P.assets) then return {} end
      local panels = {}
      for key, r in pairs(U.freeLayout.bounds) do panels[key] = {x=r.x, y=r.y, w=r.w, h=r.h} end
      local w, h = getMainWindowSize()
      return {ready=true, panels=panels, width=w, height=h, hp=U.hp.value, sp=U.sp.value,
        offline=U.disconnected and true or false, busy=P.assets.running, errors=P.lifecycle.errors,
        borders={getBorderLeft(), getBorderTop(), getBorderRight(), getBorderBottom()},
        locked=U.appearance.uiLocked ~= false, portrait=P.assets.path("assets/banner-wave.svg"),
        installed=getPackages(), version=getPackageInfo and getPackageInfo("TsunamiUI", "version") or ""}
    end
    local function write()
      local f = io.open(out..".new", "w")
      f:write(yajl.to_string(state())) f:close()
      os.rename(out..".new", out)
      tempTimer(0.1, write)
    end
    write()
    tempAlias("^unlock$", function() TacticalUI.setUILocked(false) end)
    tempAlias("^lock$", function() TacticalUI.setUILocked(true) end)
    tempAlias("^colour$", function() TacticalUI.appearance.colors.bg="#123456"; TacticalUI.saveAppearance() end)
  `);
  const file = path.join(game.home, "state.json");
  fs.rmSync(file, { force: true });
  const env = { ...process.env, HOME: game.home };
  for (const key of Object.keys(env)) if (key.startsWith("MUD_MCP_")) delete env[key];
  const child = spawn(binary, ["127.0.0.1", String(game.port), "--web", "--no-browser", "--home", game.home,
    "--script", script, ...args], { cwd: game.home, env, stdio: ["ignore", "ignore", "pipe"] });
  running.add(child);
  const exited = once(child, "exit").then(() => running.delete(child));
  const run = { child, exited, errors: "", pageErrors: [] };
  child.stderr.on("data", bytes => run.errors += bytes);
  const url = await until(() => {
    assert.equal(child.exitCode, null, run.errors);
    return run.errors.match(/Console: (\S+#[0-9a-f]{64})/)?.[1];
  }, "No console address");
  const page = run.page = await browser.newPage({ viewport });
  page.setDefaultTimeout(timeout);
  page.on("pageerror", error => run.pageErrors.push(String(error)));
  run.outside = [];
  await page.route("**/*", route => {
    if (new URL(route.request().url()).origin === new URL(url).origin || !/^http/.test(route.request().url())) return route.continue();
    run.outside.push(route.request().url());
    return route.abort();
  });
  await page.goto(url);
  await page.locator("#line:enabled").waitFor();
  run.widget = id => page.locator('[data-name="TacticalUI.' + id + '"]');
  run.state = () => { try { return JSON.parse(fs.readFileSync(file, "utf8")); } catch { return {}; } };
  run.when = (check, message) => until(() => { const s = run.state(); return s.ready && check(s) && s; }, message);
  run.type = async text => { await page.fill("#line", text); await page.press("#line", "Enter"); };
  run.log = () => page.locator("#log").textContent();
  run.stop = async signal => { child.kill(signal); await page.close(); await exited; };
  run.clean = () => {
    assert.deepEqual(run.pageErrors, []);
    assert.ok(!/Lua:/.test(run.errors), run.errors);
    assert.deepEqual(Object.values(run.state().errors ?? {}), []); // An empty Lua table is {}
    assert.deepEqual(run.outside, [], "The page asked another site for something");
  };
  return run;
}

/** The page must show each panel where the package put it, inside the window. */
const frames = { player: "player", target: "target", supplies: "supplies", map: "mapFrame", companionsPlaceholder: "companionsPlaceholder" };
async function check_panels(run, label) {
  let problem;
  for (let i = 0; i < 100; i++) {
    const s = run.state();
    problem = null;
    const origin = await run.page.evaluate(() => {
      const node = document.querySelector('[data-name="TacticalUI.player"]');
      if (!node) return; // The first frame has not arrived.
      const box = node.offsetParent.getBoundingClientRect();
      return { x: box.x, y: box.y, w: box.width, h: box.height };
    });
    if (!origin) { problem = "nothing is drawn"; await pause(50); continue; }
    const boxes = {};
    for (const [key, id] of Object.entries(frames)) {
      const want = s.panels[key], got = await run.widget(id).boundingBox();
      if (!got) { problem = key + " is not on the page"; break; }
      boxes[key] = got;
      for (const [a, b] of [[got.x - origin.x, want.x], [got.y - origin.y, want.y], [got.width, want.w], [got.height, want.h]])
        if (Math.abs(a - b) > 1.5) problem = key + " is at " + JSON.stringify(got) + ", expected " + JSON.stringify(want);
      if (got.x < origin.x - 1 || got.y < origin.y - 1 || got.x + got.width > origin.x + origin.w + 1 || got.y + got.height > origin.y + origin.h + 1)
        problem = key + " leaves the window: " + JSON.stringify(got) + " in " + JSON.stringify(origin);
    }
    if (!problem) {
      // The game text keeps the space the package reserved for it.
      const text = await run.page.locator("#log").boundingBox();
      for (const [key, box] of Object.entries(boxes)) {
        const x = Math.min(text.x + text.width, box.x + box.width) - Math.max(text.x, box.x);
        const y = Math.min(text.y + text.height, box.y + box.height) - Math.max(text.y, box.y);
        if (x > 2 && y > 2 && !run.moved) problem = key + " covers the game text";
      }
    }
    if (!problem) return s;
    await pause(50);
  }
  throw Error(label + ": " + problem);
}

async function layout() {
  const game = await profile("layout");
  const args = ["--package", archive, "--reconnect"];
  let run = await client(game, args);
  await run.when(s => s.panels.player, "TsunamiUI did not start");
  // Artwork is missing here on purpose. The interface has to work without it.
  await until(async () => (await run.log()).includes("Tsunami UI download stopped"), "No notice about missing artwork");
  assert.match(await run.log(), /Retry artwork with tui assets/);
  game.vitals(75, 50);
  await run.when(s => s.hp === 75 && s.sp === 50, "Vitals did not arrive");
  for (const [width, height] of [[1920, 1000], [1360, 900], [1120, 800], [900, 700], [1600, 900], [1920, 1000]]) {
    await run.page.setViewportSize({ width, height });
    await check_panels(run, width + "x" + height);
  }
  // Several sizes in quick succession must settle on the last one.
  for (let width = 1900; width >= 1200; width -= 50) await run.page.setViewportSize({ width, height: 900 });
  await run.page.setViewportSize({ width: 1920, height: 1000 });
  await check_panels(run, "after a drag of the window edge");

  // Move one panel by its title and resize it by a corner, as a player would.
  await run.type("unlock");
  await run.when(s => !s.locked, "Layout did not unlock");
  const before = run.state().panels.supplies;
  const drag = async (id, dx, dy) => {
    const box = await run.widget(id).boundingBox();
    const x = box.x + box.width / 2, y = box.y + box.height / 2;
    await run.page.mouse.move(x, y);
    await run.page.mouse.down();
    for (let i = 1; i <= 10; i++) { await run.page.mouse.move(x + dx * i / 10, y + dy * i / 10); await pause(16); }
    await run.page.mouse.up();
  };
  run.moved = true;
  await drag("edit.supplies.move", -160, -200);
  await run.when(s => Math.abs(s.panels.supplies.y - before.y + 200) < 16, "The panel did not move");
  // The package reports a move before the page has drawn it. Grab the corner
  // only once it has stopped where the panel now is.
  let corner;
  await until(async () => {
    const last = corner, box = await run.widget("edit.supplies.nw").boundingBox();
    corner = box.x - run.state().panels.supplies.x;
    await pause(60);
    return last !== undefined && corner === last && box.x < before.x - 140 && run.state().panels.supplies.x === box.x;
  }, "The moved panel was not drawn");
  await drag("edit.supplies.nw", -80, -40);
  await run.when(s => Math.abs(s.panels.supplies.w - before.w - 80) < 1.5, "The panel did not resize");
  await run.type("lock");
  await run.when(s => s.locked, "Layout did not lock");
  const saved = (await check_panels(run, "moved panel")).panels.supplies;

  // The game drops the connection. Panels say so, then follow the new session.
  game.socket.destroy();
  await run.when(s => s.offline, "Panels did not notice the disconnect");
  await until(() => game.connections === 2, "The client did not reconnect");
  await pause(300);
  game.vitals(25, 80);
  await run.when(s => !s.offline && s.hp === 25 && s.sp === 80, "Panels did not recover");
  assert.deepEqual(run.state().panels.supplies, saved);
  await check_panels(run, "after reconnecting");
  run.clean();
  await run.stop("SIGKILL");

  // A killed client must still have the layout, also at another window size.
  run = await client(game, args);
  run.moved = true;
  // Until the page reports its size, panels are laid out for a default one.
  await run.when(s => s.panels.supplies && s.width === 1920, "TsunamiUI did not restart at the window's size");
  const again = (await check_panels(run, "after a restart")).panels.supplies;
  for (const key of ["x", "y", "w", "h"]) assert.ok(Math.abs(again[key] - saved[key]) < 1.5, key + " changed after a restart");
  await run.page.setViewportSize({ width: 1500, height: 900 });
  const s = await until(async () => { const s = run.state(); return s.panels.supplies.w < saved.w - 20 && s; }, "The moved panel did not scale");
  assert.ok(Math.abs(s.panels.supplies.w / s.width - saved.w / 1920) < 0.03);
  await check_panels(run, "moved panel in a smaller window");
  run.clean();
  await run.stop();
  game.close();
}

const intact = (home, bundle) => Object.entries(bundle.files).every(([file, size]) => {
  try { return fs.statSync(path.join(home, bundle.name, file)).size === size; } catch { return false; }
});
const count = home => index.artwork.filter(bundle => intact(home, bundle)).length;

async function artwork() {
  const game = await profile("artwork");
  const mirror = path.join(root, "mirror");
  fs.mkdirSync(mirror);
  const place = bundle => fs.copyFileSync(path.join(assets, bundle.name + ".mpackage"), path.join(mirror, bundle.name + ".mpackage"));
  const total = index.artwork.length;
  index.artwork.forEach(place);
  const args = ["--package", archive, "--asset-dir", mirror];
  // A half-written archive: right name, wrong length.
  const broken = index.artwork[4];
  fs.truncateSync(path.join(mirror, broken.name + ".mpackage"), Math.floor(broken.bytes / 2));
  let run = await client(game, args);
  await until(async () => (await run.log()).includes("Tsunami UI download stopped"), "No notice about the damaged archive");
  assert.equal(count(game.home), 4);
  assert.ok(!fs.existsSync(path.join(game.home, broken.name)), "Damaged artwork was published");
  // Repair the download and retry with the package's own command, without a restart.
  place(broken);
  await run.type("tui assets");
  await until(() => count(game.home) >= 12, "Retrying did not install the rest");
  run.clean();
  await run.stop("SIGKILL");
  // The package never clears a download that was cut off with the client.
  const downloads = path.join(game.home, "TsunamiInterfaceState/TsunamiUI/downloads");
  const cut = fs.readdirSync(downloads);
  const kept = count(game.home);
  assert.ok(kept < total, "The client was not interrupted");

  // One installed file goes missing, as after a full disk or a careless clean-up.
  const damaged = index.artwork[1];
  fs.rmSync(path.join(game.home, damaged.name, Object.keys(damaged.files)[0]));
  run = await client(game, args);
  await until(() => count(game.home) === total, "Artwork did not recover: " + count(game.home) + " of " + total + " from " + kept);
  await run.when(s => !s.busy, "The artwork queue did not finish");
  run.clean();
  await run.stop();
  const left = fs.readdirSync(game.home).filter(name => /^\.(tmp|mist-asset-)/.test(name));
  assert.deepEqual(left, [], "Unfinished artwork was left behind");
  assert.deepEqual(fs.readdirSync(downloads).filter(name => !cut.includes(name)), [], "A finished download was left behind");

  // Everything is on disk, so a start without any artwork source is complete.
  run = await client(game, ["--package", archive]);
  const s = await run.when(s => !s.busy, "TsunamiUI did not start again");
  for (const bundle of index.artwork) assert.ok(s.installed.includes(bundle.name), bundle.name);
  assert.ok(!(await run.log()).includes("download stopped"));
  run.clean();
  await run.stop();
  game.close();
}

async function update(delay) {
  const game = await profile("update" + delay);
  const store = path.join(game.home, ".mist-packages");
  const sha = file => createHash("sha256").update(fs.readFileSync(file)).digest("hex");
  const [old, next] = [sha(previous), sha(archive)];
  fs.mkdirSync(store);
  fs.copyFileSync(previous, path.join(store, old + ".mpackage"));
  fs.writeFileSync(path.join(store, "manifest.json"), JSON.stringify({ version: 1,
    entries: [{ name: "TsunamiUI", sha256: old, xml: false, enabled: true, original: null }] }));
  const pinned = () => JSON.parse(fs.readFileSync(path.join(store, "manifest.json"), "utf8")).entries[0].sha256;
  const colour = () => JSON.parse(fs.readFileSync(path.join(game.home, "TsunamiUI/appearance.json"), "utf8")).colors.bg;
  const install = async run => {
    await run.page.locator("#line").press("Alt+o");
    // The page ignores a chosen file while it is still loading the list.
    await run.page.locator("#package-manager[open] #pm-content:not([inert])").waitFor();
    await run.page.locator("#pm-file").setInputFiles(archive);
    await run.page.check("#pm-trust");
    await run.page.click("#pm-install", { noWaitAfter: true });
  };
  let run = await client(game, []);
  await run.when(s => s.panels.player, "The previous version did not start");
  await run.type("colour");
  await until(() => { try { return colour() === "#123456"; } catch { return false; } }, "Settings were not saved");
  await install(run);
  await pause(delay);
  await run.stop("SIGKILL");
  const stage = pinned() === next ? "after" : "before";
  assert.ok([old, next].includes(pinned()));

  // Whichever version was kept has to start, with the player's settings.
  run = await client(game, []);
  await run.when(s => s.panels.player, "No version starts after an interrupted update");
  assert.equal(colour(), "#123456", "Settings were lost");
  if (pinned() === old) {
    await install(run);
    await until(() => pinned() === next, "The update did not finish");
  }
  await until(async () => { try { return (await run.widget("player").boundingBox()) && run.state().ready; } catch { return false; } }, "The update does not run");
  assert.equal(colour(), "#123456", "Settings were lost by the update");
  run.clean();
  await run.stop();
  assert.deepEqual(fs.readdirSync(store).filter(name => name.startsWith(".mist-incoming-")), [], "An unfinished archive was left behind");
  game.close();
  return stage;
}

const parts = {
  layout, artwork,
  update: async () => {
    const stages = await Promise.all([0, 15, 40, 90, 200, 500].map(update));
    console.log("Update cut off", stages.join(", "), "the switch");
  }
};
const chosen = process.argv.length > 2 ? process.argv.slice(2) : Object.keys(parts);
let failed = false;
try {
  for (const result of await Promise.allSettled(chosen.map(async name => { await parts[name](); console.log("TsunamiUI " + name + " passed"); })))
    if (result.status === "rejected") { failed = true; console.error(result.reason); }
} finally {
  for (const child of running) child.kill("SIGKILL");
  await browser.close();
  fs.rmSync(root, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
