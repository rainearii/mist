// Plays a small game in the browser version.
// Usage: CHROMIUM=... node web/test.mjs FOLDER
// FOLDER is from tools/webpage.py.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import http from "node:http";
import { extname, join } from "node:path";
import { chromium } from "../ui/node_modules/playwright-core/index.mjs";

const folder = process.argv[2];
const own = { name: "Test game", host: "game.example", port: 4000, tls: true };
const other = { name: "Other <b>game</b>", host: "other.example", port: 23, tls: false, note: "For the test" };
let games = [own];
const GMCP = 201;
const policy = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; style-src 'self'; connect-src 'self'; "
    + "img-src 'self' data: blob:; media-src blob:; base-uri 'none'; form-action 'none'; frame-src 'self'; frame-ancestors 'self'";
const types = { ".js": "text/javascript", ".css": "text/css", ".html": "text/html", ".svg": "image/svg+xml", ".wasm": "application/wasm" };

// The gateway and the game in one: Telnet bytes in WebSocket frames.
const asked = [], commands = [];
const wrong = "Mistyped-Secret-1", password = "Right-Secret-2";
let refuse = false, unreadable = false, missing;
function game(socket) {
    const send = (bytes) => {
        assert.ok(bytes.length < 126, "one short frame is enough here");
        socket.write(Buffer.concat([Buffer.from([0x82, bytes.length]), bytes]));
    };
    const room = () => send(Buffer.concat([Buffer.from([255, 250, GMCP]), Buffer.from('room {"id":7}'), Buffer.from([255, 240])]));
    let frames = Buffer.alloc(0), line = "", hidden = false;
    const ask = () => {
        hidden = true;
        send(Buffer.from("Account password: "));
        send(Buffer.from([255, 251, 1]));
    };
    socket.on("error", () => {});
    socket.on("data", (data) => {
        frames = Buffer.concat([frames, data]);
        while (frames.length >= 6) {
            const short = frames[1] & 127, at = short === 126 ? 4 : 2;
            const size = short === 126 ? frames.readUInt16BE(2) : short;
            assert.ok(short < 127, "the client never sends this much");
            if (frames.length < at + 4 + size)
                return;
            const mask = frames.subarray(at, at + 4);
            const body = Buffer.from(frames.subarray(at + 4, at + 4 + size).map((byte, i) => byte ^ mask[i % 4]));
            const kind = frames[0] & 15;
            frames = frames.subarray(at + 4 + size);
            if (kind === 8)
                return socket.end();
            if (body.includes(Buffer.from([255, 253, GMCP])))
                room();
            for (const letter of body.toString("latin1")) {
                if (letter !== "\n") {
                    line += letter;
                    continue;
                }
                const command = line.replace(/\xff\xfa.*?\xff\xf0/gs, "").replace(/\xff[\xfb-\xfe]./gs, "").trim();
                line = "";
                commands.push(command);
                if (command === "sign in") {
                    ask();
                    continue;
                }
                if (hidden && command !== password) {
                    send(Buffer.from("\r\nWrong password.\r\n"));
                    ask();
                    continue;
                }
                if (hidden) {
                    hidden = false;
                    send(Buffer.from("\r\n1) Your character\r\n"));
                    send(Buffer.from([255, 252, 1]));
                    continue;
                }
                send(Buffer.from(`You typed ${command}.\r\n`));
            }
        }
    });
    send(Buffer.from([255, 251, GMCP]));
    send(Buffer.from("Welcome to the test game.\r\n"));
}

const server = http.createServer((request, response) => {
    // Below another site's address, so nothing may ask for a file at the root.
    const [, name = "index.html"] = /^\/games\/([\w.-]+)?$/.exec(new URL(request.url, "http://x").pathname) ?? [, ""];
    if (name === "games.json")
        return response.end(JSON.stringify(games));
    const file = join(folder, name);
    if (!name || name === missing || !existsSync(file))
        return response.writeHead(404).end();
    response.writeHead(200, { "content-type": types[extname(name)] ?? "application/octet-stream", "content-security-policy": policy });
    // Like a browser whose database is damaged.
    if (unreadable && name === "worker.js")
        response.write('IDBFactory.prototype.open = () => { throw new Error("damaged"); };\n');
    response.end(readFileSync(file));
});
server.on("upgrade", (request, socket) => {
    asked.push(request.url);
    const key = createHash("sha1").update(request.headers["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest("base64");
    socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${key}\r\n\r\n`);
    if (!refuse)
        return game(socket);
    // Close code 1008 with a reason, as a gateway does for a game it does not carry.
    const reason = Buffer.concat([Buffer.from([1008 >> 8, 1008 & 255]), Buffer.from("Only game.example here")]);
    socket.on("error", () => {});
    socket.on("data", () => {});
    socket.end(Buffer.concat([Buffer.from([0x88, reason.length]), reason]));
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
const address = `http://127.0.0.1:${server.address().port}/games/`;

const script = `
function room() addAreaName("Docks") addRoom(7) setRoomArea(7, "Docks") setRoomName(7, "Pier") centerview(7) end
registerAnonymousEventHandler("gmcp.room", "room")
room()`;
const alias = `
local file = io.open(getMudletHomeDir() .. "/count", "r")
local count = file and tonumber(file:read("*a")) or 0
if file then file:close() end
file = assert(io.open(getMudletHomeDir() .. "/count", "w")) file:write(count + 1) file:close()
echo("count " .. count + 1 .. " in " .. _VERSION .. "\\n")`;
const pack = `<MudletPackage><ScriptPackage><Script isActive="yes"><name>map</name><script><![CDATA[${script}]]></script></Script></ScriptPackage>
<AliasPackage><Alias isActive="yes"><name>count</name><script><![CDATA[${alias}]]></script><command></command><regex>^count$</regex></Alias>
<Alias isActive="yes"><name>away</name><script>connectToServer("other.example", 23)</script><command></command><regex>^away$</regex></Alias></AliasPackage></MudletPackage>`;

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
    const context = await browser.newContext({ viewport: { width: 1600, height: 900 } });
    const errors = [];
    const open = async (search = "") => {
        const page = await context.newPage();
        page.setDefaultTimeout(15000);
        page.on("pageerror", (error) => errors.push(error.message));
        page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
        await page.goto(address + (search && "play.html" + search));
        await page.waitForURL("**/games/play.html" + search);
        return page;
    };
    const play = async (page) => {
        const frame = await (await page.waitForSelector("iframe")).contentFrame();
        await frame.locator("#line:enabled").waitFor();
        return frame;
    };
    const say = async (frame, text, answer) => {
        await frame.fill("#line", text);
        await frame.press("#line", "Enter");
        await frame.waitForFunction((answer) => document.getElementById("log").textContent.includes(answer), answer);
    };
    const pier = (frame) => frame.waitForFunction(() => current?.map?.rooms.some((room) => room.current && room.name === "Pier"));

    const saved = (page) => page.evaluate(async () => {
        let all = JSON.stringify([{ ...localStorage }, { ...sessionStorage }]);
        for (const { name } of await indexedDB.databases()) {
            const db = await new Promise((done) => { indexedDB.open(name).onsuccess = (event) => done(event.target.result); });
            for (const store of db.objectStoreNames) {
                const files = await new Promise((done) => {
                    db.transaction(store).objectStore(store).getAll().onsuccess = (event) => done(event.target.result);
                });
                for (const { contents } of files)
                    all += contents ? new TextDecoder("latin1").decode(contents) : "";
            }
            db.close();
        }
        return all;
    });
    const form = (page) => page.locator("#login");
    const submit = async (page, name, secret) => {
        await page.fill("#login [name=username]", name);
        await page.fill("#login [name=password]", secret);
        await page.press("#login [name=password]", "Enter");
        assert.equal(await page.inputValue("#login [name=password]"), "", "the page must not keep the password");
    };

    let page = await open(), frame = await play(page);
    await form(page).waitFor();
    assert.equal(await page.evaluate(() => document.activeElement.tagName), "IFRAME", "typing still goes to the game");
    // A new player is offered the tour once. The notepad is checked again after a reload.
    await frame.click("#tour-end");
    await frame.press("#line", "Alt+n");
    await frame.fill("#notepad-text:not([readonly])", "The key is under the mat");
    await frame.locator("#notepad-status:text('Saved')").waitFor();
    await frame.click("#notepad-close");
    await say(frame, "look", "You typed look.");
    assert.match(asked[0], /^\/games\/gateway\?host=game\.example&port=4000$/);
    assert.equal(await page.title(), "Test game – M*st");
    assert.equal(await page.locator("#login-games").isVisible(), false);

    // Opens beside the game, not over it.
    assert.deepEqual(await frame.locator("#about-dialog a").evaluate((link) => [link.getAttribute("href"), link.target]), ["licences.html", "_blank"]);

    // Installing reloads the console, and the game stays connected.
    await frame.press("#line", "Alt+o");
    await frame.click("#pm-installed");
    await frame.setInputFiles("#pm-file", { name: "Trial.xml", mimeType: "text/xml", buffer: Buffer.from(pack) });
    await frame.check("#pm-trust");
    const reloaded = frame.waitForNavigation({ waitUntil: "load" });
    await frame.click("#pm-install");
    await reloaded;
    await frame.locator("#package-manager[open]").waitFor();
    await frame.press("#pm-search", "Escape");
    await say(frame, "count", "count 1 in Lua 5.1");
    if (!await frame.locator("#side").isVisible())
        await frame.click("#toggle");
    await pier(frame);
    assert.equal(asked.length, 1, "the package change must not drop the game");
    assert.ok(!commands.includes("count"), "the alias must keep its command");
    await page.waitForTimeout(500);

    // A password is never recalled or saved. Recall ends with the page.
    await frame.fill("#line", "sign in");
    await frame.press("#line", "Enter");
    for (const secret of [wrong, password]) {
        await frame.locator("#line[type=password]:enabled").waitFor();
        await frame.fill("#line", secret);
        await frame.press("#line", "Enter");
        await frame.getByText(secret === wrong ? "Wrong password." : "1) Your character").first().waitFor();
        assert.equal(await form(page).isVisible(), true);
    }
    // Logging in by hand also puts the login form away.
    await form(page).waitFor({ state: "hidden" });
    await frame.locator("#line[type=text]:enabled").waitFor();
    assert.deepEqual(commands.slice(-3), ["sign in", wrong, password]);
    await say(frame, "north", "You typed north.");
    await frame.press("#line", "Control+r");
    await frame.locator("#recall-list [role=option]").first().waitFor();
    const recalled = await frame.locator("#recall-list [role=option]").allInnerTexts();
    assert.deepEqual(recalled.map((text) => text.trim()), ["north", "sign in", "count"]);
    await frame.press("#recall-filter", "Escape");
    await page.waitForTimeout(500);
    const stored = await saved(page);
    assert.ok(stored.includes("Pier"), "the saved profile was read");
    for (const text of [wrong, password, "sign in"])
        assert.ok(!stored.includes(text), `${text} was saved`);

    // The form logs in once per try, comes back after a refusal and leaves no trace.
    await page.reload();
    frame = await play(page);
    await form(page).waitFor();
    await frame.press("#line", "Alt+n");
    await frame.locator("#notepad-text:not([readonly])").waitFor();
    assert.equal(await frame.inputValue("#notepad-text"), "The key is under the mat");
    await frame.click("#notepad-close");
    assert.equal(await frame.locator("#tour").isVisible(), false, "the tour is offered once");
    let before = commands.length;
    await submit(page, "sign in", wrong);
    await page.getByText("asked for the password again").waitFor();
    assert.deepEqual(commands.slice(before), ["sign in", wrong]);
    assert.equal(await page.inputValue("#login [name=username]"), "sign in");
    await page.fill("#login [name=password]", password);
    await page.click("#login button:text('Log in')");
    await form(page).waitFor({ state: "hidden" });
    assert.deepEqual(commands.slice(before), ["sign in", wrong, password]);
    assert.equal(await page.inputValue("#login [name=username]"), "");
    await say(frame, "south", "You typed south.");
    await frame.press("#line", "Control+r");
    await frame.locator("#recall-list [role=option]").first().waitFor();
    const again = await frame.locator("#recall-list [role=option]").allInnerTexts();
    assert.deepEqual(again.map((text) => text.trim()), ["south"]);
    await frame.press("#recall-filter", "Escape");
    const shown = await frame.locator("body").innerText();
    await page.waitForTimeout(500);
    const kept = await saved(page);
    for (const text of [wrong, password])
        assert.ok(!kept.includes(text) && !shown.includes(text), `${text} was kept`);

    // Closing the form is for as long as the page is open.
    await page.reload();
    frame = await play(page);
    await form(page).waitFor();
    await page.click("#login-close");
    await form(page).waitFor({ state: "hidden" });
    asked.length = 1;

    // The profile is one client's at a time.
    const second = await open();
    await second.locator("#notice:visible").waitFor();
    assert.match(await second.locator("#notice").innerText(), /already open in another tab/);
    await second.close();
    assert.equal(asked.length, 1, "the refused tab must not connect");

    // A page that could not read the profile shows why, and does not keep it from the next tab.
    await page.close();
    unreadable = true;
    const failed = await open();
    await failed.locator("#notice:visible").waitFor();
    assert.match(await failed.locator("#notice").innerText(), /could not be read: damaged/);
    assert.equal(asked.length, 1, "a page without its profile must not connect");
    unreadable = false;
    // Nor does one that could not load the program. Its errors are expected.
    missing = "mist_client.wasm";
    const partial = await context.newPage();
    await partial.goto(address + "play.html");
    await partial.locator("#notice:visible").waitFor();
    assert.match(await partial.locator("#notice").innerText(), /could not start/);
    missing = undefined;
    page = await open();
    await play(page);
    assert.equal(await failed.locator("#notice").isVisible(), true);
    await failed.close();
    await partial.close();
    asked.length = 1;

    // Loading many times must not lose files either.
    for (let count = 2; count < 6; count++) {
        await page.close();
        page = await open();
        frame = await play(page);
        await say(frame, "count", `count ${count} in Lua 5.1`);
        await page.waitForTimeout(300);
    }
    await page.reload();
    frame = await play(page);
    await frame.press("#line", "ArrowUp");
    assert.equal(await frame.inputValue("#line"), "");
    await say(frame, "count", "count 6 in Lua 5.1");
    await pier(frame);
    assert.equal(await page.locator("#notice").isVisible(), false);

    // A change made just before a reload is kept.
    for (let count = 7; count < 13; count++) {
        await say(frame, "count", `count ${count} in Lua 5.1`);
        await page.reload();
        frame = await play(page);
    }

    // What the gateway says about a refusal reaches the player.
    refuse = true;
    await page.reload();
    frame = await (await page.waitForSelector("iframe")).contentFrame();
    await frame.getByText("Only game.example here").first().waitFor();
    refuse = false;

    // With one game, the page's address cannot name another.
    asked.length = 0;
    await page.goto(address + "play.html?host=other.example&port=23");
    await play(page);
    assert.deepEqual(asked, ["/games/gateway?host=game.example&port=4000"]);
    assert.equal(await page.locator("#games").isVisible(), false);

    // A new build has none, and the page's address cannot supply one.
    games = [];
    asked.length = 0;
    await page.goto(address + "play.html?host=game.example&port=4000");
    await page.getByText("This site has no game set up yet.").waitFor();
    await page.waitForTimeout(500);
    assert.deepEqual(asked, []);
    assert.equal(JSON.parse(readFileSync(join(folder, "games.json"))).length, 0);

    // With several, nothing starts before one is chosen. An unlisted one is not offered.
    games = [other, own];
    asked.length = 0;
    for (const search of ["", "?host=elsewhere.example&port=23"]) {
        await page.goto(address + "play.html" + search);
        await page.locator("#games").waitFor();
        assert.equal(await page.locator("iframe").isVisible(), false);
        assert.deepEqual(await page.locator("#recent a").allInnerTexts(), ["Test game\nTLS"]);
        assert.deepEqual(await page.locator("#all a").allInnerTexts(), ["Other <b>game</b>\nTelnet · For the test"]);
    }
    await page.waitForTimeout(500);
    assert.deepEqual(asked, []);
    const licences = await context.newPage();
    await licences.goto(new URL(await page.getAttribute("#games > p a", "href"), page.url()).href);
    const notices = await licences.innerText("pre");
    for (const part of ["GNU GENERAL PUBLIC LICENSE", "Rust standard library", "Emscripten", "Source code of this version: https://"])
        assert.ok(notices.includes(part), part);
    assert.ok(await licences.evaluate(() => document.body.scrollHeight > document.body.clientHeight && getComputedStyle(document.body).overflowY === "auto"));
    await licences.close();
    await page.click("#all a");
    frame = await play(page);
    assert.equal(await frame.innerText("#transport"), "Unencrypted Telnet");
    assert.deepEqual(asked, ["/games/gateway?host=other.example&port=23"]);
    // The other game's package and files are not here.
    await say(frame, "count", "You typed count.");
    await page.waitForTimeout(500);
    await page.click("#login-games");
    await page.locator("#games").waitFor();
    assert.deepEqual(await page.locator("#recent a").allInnerTexts(), ["Other <b>game</b>\nTelnet · For the test", "Test game\nTLS"]);
    await page.click("#recent a:text('Test game')");
    frame = await play(page);
    await say(frame, "count", "count 13 in Lua 5.1");
    assert.equal(await frame.innerText("#transport"), "TLS");
    // A script's switch to the other game does not take the label along.
    asked.length = 0;
    await frame.fill("#line", "away");
    await frame.press("#line", "Enter");
    await frame.locator("#transport:text-is('Unencrypted Telnet')").waitFor();
    await frame.locator("#line:enabled").waitFor();
    assert.deepEqual(asked, ["/games/gateway?host=other.example&port=23"]);
    await page.goBack();
    await page.locator("#games").waitFor();
    assert.deepEqual(errors, []);
    console.log("browser version: ok");
} finally {
    await browser.close();
    server.close();
    server.closeAllConnections();
}
