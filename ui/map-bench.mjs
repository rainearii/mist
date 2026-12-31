// Times a real client and browser on a synthetic map: AREAS areas of SIDE x
// SIDE x FLOORS rooms (default 6 x 40 x 40 x 5 = 48,000 rooms).
//   CHROMIUM=... MUD_CLIENT=<release mist-client> node ui/map-bench.mjs [areas side floors] [3d]
// "3d" times only the atlas's 3D view, on emulated WebGL: an upper bound. That
// emulation also slows 2D canvases badly, so 2D is timed without it.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";

const [areas, side, floors] = [6, 40, 5].map((d, i) => Number(process.argv[2 + i] ?? d));
const each = side * side * floors;
const until = async (test, what, ms = 60000) => {
  for (const end = Date.now() + ms; Date.now() < end; await pause(5)) if (await test()) return;
  throw Error("Timed out waiting for " + what);
};
const report = (name, ms, note = "") => console.log(`${name.padEnd(46)} ${ms.toFixed(1).padStart(9)} ms  ${note}`);
const middle = list => list.sort((a, b) => a - b)[list.length >> 1];
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-mapbench-"));
const script = path.join(home, "world.lua");
fs.writeFileSync(script, `
  local function timed(name, f) local t=getEpoch(); local r=f(); send(string.format("T %s|%.3f|%s",name,(getEpoch()-t)*1000,tostring(r or "")),false) end
  local S,F=${side},${floors}
  local function id(a,x,y,z) return (a-1)*S*S*F+z*S*S+y*S+x+1 end
  tempExactMatchTrigger("build", function() timed("Lua: create the map", function()
    for a=1,${areas} do
      local area=addAreaName("Area "..a)
      for z=0,F-1 do for y=0,S-1 do for x=0,S-1 do
        local r=id(a,x,y,z)
        addRoom(r,area); setRoomName(r,"Room "..r); setRoomCoordinates(r,x*2,y*2,z); setRoomEnv(r,257+r%8)
      end end end
      for z=0,F-1 do for y=0,S-1 do for x=0,S-1 do
        local r=id(a,x,y,z)
        if x<S-1 then setExit(r,id(a,x+1,y,z),"east"); setExit(id(a,x+1,y,z),r,"west") end
        if y<S-1 then setExit(r,id(a,x,y+1,z),"north"); setExit(id(a,x,y+1,z),r,"south") end
        if z<F-1 and x%8==0 and y%8==0 then setExit(r,id(a,x,y,z+1),"up"); setExit(id(a,x,y,z+1),r,"down") end
      end end end
      if a>1 then setExit(id(a-1,S-1,S-1,F-1),id(a,0,0,0),"in"); setExit(id(a,0,0,0),id(a-1,S-1,S-1,F-1),"out") end
    end
    centerview(1)
  end) end)
  tempExactMatchTrigger("paths", function()
    timed("Lua: first getPath, corner to corner", function() return getPath(1,id(1,S-1,S-1,F-1)) and #speedWalkDir end)
    timed("Lua: second getPath", function() return getPath(1,id(1,S-1,S-1,F-1)) and #speedWalkDir end)
    timed("Lua: getPath across every area", function() return getPath(1,id(${areas},S-1,S-1,F-1)) and #speedWalkDir end)
    setRoomChar(5,"x"); setExit(5,6,"southeast")
    timed("Lua: getPath after one new exit", function() return getPath(1,id(1,S-1,S-1,F-1)) and #speedWalkDir end)
  end)
  tempExactMatchTrigger("save", function()
    timed("Lua: saveMap", function() return saveMap(getMudletHomeDir().."/bench.dat") end)
    timed("Lua: loadMap", function() return loadMap(getMudletHomeDir().."/bench.dat") end)
    centerview(1)
  end)
  tempRegexTrigger("^at (\\\\d+)$", function() centerview(tonumber(matches[2])) end)
  tempRegexTrigger("^mark (\\\\d+)$", function() centerview(tonumber(matches[2])); setRoomChar(tonumber(matches[2]),"x") end)
`);
const only3d = process.argv.includes("3d");
const server = net.createServer();
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true,
  args: only3d ? ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"] : [] });
let child, socket, received = "", diagnostics = "";
try {
  server.on("connection", peer => { socket = peer; peer.on("data", b => {
    received += b.toString("latin1");
    for (let m; (m = received.match(/T ([^|\n]+)\|([\d.]+)\|([^\r\n]*)\r?\n/)); received = received.replace(m[0], ""))
      report(m[1], Number(m[2]), m[3]), done.add(m[1]);
  }); });
  const done = new Set();
  server.listen(0, "127.0.0.1"); await once(server, "listening");
  child = spawn(process.env.MUD_CLIENT, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
    { stdio: ["ignore", "ignore", "pipe"] });
  child.stderr.on("data", b => diagnostics += b);
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics), "the client");
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  page.setDefaultTimeout(60000);
  page.on("pageerror", e => console.log("PAGE ERROR", e.message));
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
  console.log(`${areas} areas x ${each} rooms on ${floors} floors = ${areas * each} rooms`);
  const seen = text => page.waitForFunction(t => document.querySelector("#log")?.lastElementChild?.previousElementSibling?.textContent.includes(t) ||
    document.querySelector("#log")?.textContent.includes(t), text, { polling: 5 });
  const lines = async tag => {
    const start = performance.now();
    for (let i = 0; i < 40; i++) { socket.write(`some game text ${i} ${tag}\n`); await pause(5); }
    socket.write(`end ${tag}\n`); await seen(`end ${tag}`);
    report(`40 lines, 5 ms apart (${tag})`, performance.now() - start);
  };
  if (!only3d) await lines("empty map");
  socket.write("build\n"); await until(() => done.has("Lua: create the map"), "the map");
  await page.waitForFunction(() => current?.map?.rooms.length > 0);
  if (!only3d) {
    await lines("large map");
    const walk = async (verb, name) => {
      const times = [];
      for (let i = 0; i < 20; i++) {
        const room = side + 2 + i, start = performance.now();
        socket.write(`${verb} ${room}\n`);
        await page.waitForFunction(id => current?.map?.rooms.some(r => r.id === id && r.current), room, { polling: 2 });
        times.push(performance.now() - start);
      }
      report(name, middle(times), `worst ${times.at(-1).toFixed(0)}`);
    };
    await walk("at", "Walk one room, until the page has it");
    await walk("mark", "Walk and change one room");
    socket.write("paths\n"); await until(() => done.has("Lua: getPath after one new exit"), "paths");
    socket.write("save\n"); await until(() => done.has("Lua: loadMap"), "save");
    await page.waitForFunction(() => current?.map?.rooms.length > 0);
    // The autosave runs on the session thread about 10 s after a change.
    socket.write("mark 50\n");
    let worst = 0; const saved = path.join(home, "map/autosave.dat"), before = fs.existsSync(saved) ? fs.statSync(saved).mtimeMs : 0;
    for (let i = 0; i < 700 && !(fs.existsSync(saved) && fs.statSync(saved).mtimeMs > before); i++) {
      const start = performance.now(); socket.write(`tick ${i}.\n`); await seen(`tick ${i}.`);
      worst = Math.max(worst, performance.now() - start); await pause(20);
    }
    report("Longest wait for a line around an autosave", worst, fs.existsSync(saved) ? `${(fs.statSync(saved).size / 1e6).toFixed(1)} MB` : "never saved");
  }
  const reply = page.waitForResponse(r => r.url().endsWith("/atlas"));
  let start = performance.now();
  await page.click("#atlas-open");
  const sent = await reply; report("Atlas: reply", performance.now() - start, `${((await sent.body()).length / 1e6).toFixed(2)} MB`);
  await page.waitForFunction(() => /rooms ·/.test(document.querySelector("#atlas-dialog")?.textContent ?? ""));
  report("Atlas: open and drawn", performance.now() - start);
  const wheel = async (name, target, delta) => {
    const box = await page.locator(target).boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    const frames = await page.evaluate(() => { window.frames_ = []; let last = performance.now();
      const step = now => { window.frames_.push(now - last); last = now; if (window.frames_) window.raf_ = requestAnimationFrame(step); };
      window.raf_ = requestAnimationFrame(step); });
    for (let i = 0; i < 30; i++) { await page.mouse.wheel(0, delta); await pause(10); }
    const list = await page.evaluate(() => { cancelAnimationFrame(window.raf_); return window.frames_.slice(2); });
    report(name, middle(list), `worst frame ${Math.max(...list).toFixed(0)}`);
  };
  if (!only3d) {
    await wheel("Atlas 2D: zoom out, frame", "#atlas-canvas", 120);
    await wheel("Atlas 2D: zoom in, frame", "#atlas-canvas", -120);
  } else {
    start = performance.now();
    await page.click("#atlas-3d"); await page.locator("#atlas-body .map3d").waitFor();
    await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    report("Atlas 3D: switch on", performance.now() - start);
    await wheel("Atlas 3D: zoom, frame", "#atlas-body canvas.map3d", 120);
  }
} finally {
  child?.kill(); socket?.destroy(); server.close(); await browser.close(); fs.rmSync(home, { recursive: true, force: true });
}
