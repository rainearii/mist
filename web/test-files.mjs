// Edits files of a game in the browser version, with the example game of tools/edit-game.mjs.
// Usage: CHROMIUM=... node web/test-files.mjs FOLDER
// FOLDER is from tools/webpage.py.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { EventEmitter } from "node:events";
import { existsSync, readFileSync } from "node:fs";
import http from "node:http";
import { extname, join } from "node:path";
import { chromium } from "../ui/node_modules/playwright-core/index.mjs";
import { files, play } from "../tools/edit-game.mjs";

const folder = process.argv[2], all = files();
const types = { ".js": "text/javascript", ".css": "text/css", ".html": "text/html", ".svg": "image/svg+xml", ".wasm": "application/wasm" };
const server = http.createServer((request, response) => {
    const name = new URL(request.url, "http://x").pathname.slice(1) || "index.html";
    if (name === "games.json")
        return response.end(JSON.stringify([{ name: "Test game", host: "game.example", port: 4000, tls: true }]));
    if (!/^[\w.-]+$/.test(name) || !existsSync(join(folder, name)))
        return response.writeHead(404).end();
    response.writeHead(200, { "content-type": types[extname(name)] ?? "application/octet-stream" });
    response.end(readFileSync(join(folder, name)));
});

/** The gateway: what the game sees as its connection, over WebSocket frames. */
function gateway(socket) {
    const game = new EventEmitter();
    game.write = (data) => {
        // In pieces, so that each length fits the short forms.
        const bytes = Buffer.from(data);
        for (let at = 0; at < bytes.length; at += 60000) {
            const piece = bytes.subarray(at, at + 60000), size = piece.length;
            socket.write(Buffer.concat([Buffer.from(size < 126 ? [0x82, size] : [0x82, 126, size >> 8, size & 255]), piece]));
        }
        return true;
    };
    game.end = () => socket.end();
    let frames = Buffer.alloc(0);
    socket.on("error", () => {});
    socket.on("data", (data) => {
        frames = Buffer.concat([frames, data]);
        while (frames.length >= 2) {
            const short = frames[1] & 127, at = short === 127 ? 10 : short === 126 ? 4 : 2;
            if (frames.length < at + 4)
                return;
            const size = short === 127 ? Number(frames.readBigUInt64BE(2)) : short === 126 ? frames.readUInt16BE(2) : short;
            if (frames.length < at + 4 + size)
                return;
            const mask = frames.subarray(at, at + 4), kind = frames[0] & 15;
            const body = Buffer.from(frames.subarray(at + 4, at + 4 + size).map((byte, i) => byte ^ mask[i % 4]));
            frames = frames.subarray(at + 4 + size);
            if (kind === 8)
                return socket.end();
            if (kind <= 2)
                game.emit("data", body);
        }
    });
    return game;
}
server.on("upgrade", (request, socket) => {
    const key = createHash("sha1").update(request.headers["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest("base64");
    socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${key}\r\n\r\n`);
    play(gateway(socket), all);
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
    const page = await browser.newPage({ viewport: { width: 1400, height: 900 } }), errors = [];
    page.setDefaultTimeout(15000);
    page.on("pageerror", (error) => errors.push(error.message));
    page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
    await page.goto(`http://127.0.0.1:${server.address().port}/`);
    const frame = await (await page.waitForSelector("iframe")).contentFrame();
    await frame.locator("#line:enabled").waitFor();
    await frame.click("#tour-end");
    const edit = async (name) => {
        await frame.fill("#line", `edit ${name}`);
        await frame.press("#line", "Enter");
        await frame.waitForFunction((text) => {
            const area = document.getElementById("files-text");
            return area.value === text && !area.readOnly && !area.closest("[hidden]");
        }, all.get(name).text);
    };
    /** Writes at the end of the open file and saves it. */
    const save = async (name, more) => {
        const text = all.get(name).text + more;
        await frame.press("#files-text", "Control+End");
        await page.keyboard.insertText(more);
        await frame.press("#files-text", "Control+s");
        await frame.locator("#files-status:text('Saved')").waitFor();
        assert.ok(all.get(name).text === text, `${name} is not what was written`);
    };
    await edit("/hall/greeting.txt");
    await save("/hall/greeting.txt", "\nMind the cat 🐈 “here”.\n");
    // Long enough for many messages in both directions.
    await edit("/hall/book.txt");
    await save("/hall/book.txt", "\nThe end 🐈.");
    assert.deepEqual(errors, []);
    console.log("ok");
} finally {
    if (process.env.SHOT) await browser.contexts()[0]?.pages()[0]?.screenshot({ path: process.env.SHOT });
    await browser.close();
    server.closeAllConnections();
    server.close();
    setTimeout(() => process.exit(), 500).unref();
}
