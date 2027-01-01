// quit.mjs: a client that is gone before it answers has quit. One that refuses, or was never there, has not.
import assert from "node:assert/strict";
import http from "node:http";
import { once } from "node:events";
import { quit } from "./quit.mjs";

let answer;
const server = http.createServer((request, response) => request.resume().on("end", () => answer(request, response)));
server.listen(0, "127.0.0.1");
await once(server, "listening");
const said = `Console: http://127.0.0.1:${server.address().port}/#abc\n`;
const asked = [];
answer = (request, response) => { asked.push(request.method, request.url, request.headers.authorization); response.writeHead(204).end(); };
await quit(said);
assert.deepEqual(asked, ["POST", "/input", "Bearer abc"]);
answer = request => request.socket.destroy();
await quit(said);
answer = request => request.socket.resetAndDestroy();
await quit(said);
answer = (request, response) => response.writeHead(401).end();
await assert.rejects(quit(said), assert.AssertionError);
server.close();
server.closeAllConnections();
await once(server, "close");
await assert.rejects(quit(said), { message: "fetch failed" });
console.log("Quitting a test's client passed");
