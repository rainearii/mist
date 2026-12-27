// Exercise the real session and authenticated console across a dropped socket.
// Run from the repository root after building mist-client. No browser needed.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const server = net.createServer();
const peers = [];
let diagnostics = "";
let child;
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-walk-"));
async function until(check) {
  for (let i = 0; i < 200; ++i) {
    const result = await check();
    if (result) return result;
    if (child.exitCode !== null) throw Error("Client exited early");
    await sleep(40);
  }
  throw Error("Timed out waiting for " + check);
}
try {
  server.on("connection", (socket) => {
    const peer = { socket, data: "" };
    peers.push(peer);
    socket.on("data", (chunk) => (peer.data += chunk.toString("latin1")));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const map = path.join(home, "islands.xml");
  const xml = `<map>
    <areas><area id="7" name="Islands"/></areas>
    <rooms>
      <room id="1" area="7" title="Pier"><coord x="1" y="0" z="0"/><exit direction="east" target="2"/></room>
      <room id="2" area="7" title="Landing"><coord x="2" y="0" z="0"/><exit direction="east" target="3"/></room>
      <room id="3" area="7" title="Beach"><coord x="3" y="0" z="0"/></room>
    </rooms>
  </map>`;
  fs.writeFileSync(map, xml);
  const script = path.join(home, "map.lua");
  fs.writeFileSync(
    script,
    `
    assert(getRoomName(1) == "Pier" and getRoomAreaName(7) == "Islands")
    registerAnonymousEventHandler("sysConnectionEvent",function() centerview(1) end)
    tempExactMatchTrigger("landing",function() centerview(2) end)
  `,
  );
  const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
  child = spawn(
    binary,
    ["127.0.0.1", String(server.address().port), "--web", "--reconnect", "--home", home,
      "--map", map, "--room", "1", "--script", script],
    { stdio: ["ignore", "ignore", "pipe"] },
  );
  child.stderr.on("data", (chunk) => (diagnostics += chunk.toString()));
  const [, base, token] = await until(() =>
    diagnostics.match(/Console: (http:\/\/127\.0\.0\.1:\d+\/)#([a-f0-9]{64})/),
  );
  const headers = { Authorization: "Bearer " + token, "Content-Type": "application/json" };
  async function post(type, args = {}) {
    const response = await fetch(base + "input", {
      method: "POST",
      headers,
      body: JSON.stringify({ type, ...args }),
    });
    assert.equal(response.status, 204);
  }
  function state(check) {
    return until(async () => {
      const s = await (await fetch(base + "state", { headers })).json();
      return check(s) && s;
    });
  }
  async function preview() {
    await post("preview", { from: 1, to: 3 });
    const s = await state((s) => s.walk?.status === "preview");
    assert.deepEqual(s.walk.rooms, [1, 2, 3]);
    return s.walk.id;
  }
  const initial = await state((s) => s.connected);
  assert.equal(initial.map.area, "Islands");
  assert.equal(initial.map.rooms.find(r => r.current).name, "Pier");
  const first = peers[0];
  const id = await preview();
  assert.equal(first.data, "");
  await post("walk", { id });
  await until(() => first.data === "e\r\n");
  first.socket.end();
  await state((s) => s.connected === false && s.walk === null);
  await until(() => peers.length === 2);
  await state((s) => s.connected && s.walk === null);
  const second = peers[1];
  const next = await preview();
  assert.notEqual(id, next);
  // A delayed confirmation from the previous connection cannot start this route.
  await post("walk", { id });
  await post("send", { text: "look", secret: false });
  await until(() => second.data.endsWith("look\r\n"));
  assert.equal(second.data, "look\r\n");
  await state((s) => s.walk === null);
  await post("walk", { id: await preview() });
  await until(() => second.data.endsWith("e\r\n"));
  await post("send", { text: "stop", secret: false });
  await state((s) => s.walk === null);
  second.socket.write("landing\r\n");
  await state((s) => s.map?.rooms.some((r) => r.current && r.id === 2));
  await post("send", { text: "check", secret: false });
  await until(() => second.data.endsWith("check\r\n"));
  assert.equal(second.data, "look\r\ne\r\nstop\r\ncheck\r\n");
  await post("quit");
  await until(() => child.exitCode === 0);
  assert.equal(fs.readFileSync(map, "utf8"), xml);
  console.log("XML import, walk reconnect and manual interruption checks passed");
} finally {
  if (child && child.exitCode === null) child.kill();
  for (const { socket } of peers) socket.destroy();
  server.close();
  fs.rmSync(home, { recursive: true, force: true });
}
