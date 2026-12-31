// Signs in M*st's desktop program through web/desktop.html, with this test as that program.
// Usage: CHROMIUM=... node web/test-desktop-passkey.mjs [--server] [FOLDER]
// FOLDER is from tools/webpage.py, or else web/ itself. Needs `npm ci` in server/.
// A stand-in below plays the gateway; --server tests server/server.js instead.
import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, randomBytes, verify } from "node:crypto";
import { once } from "node:events";
import http from "node:http";
import net from "node:net";
import { fileURLToPath } from "node:url";
import { chromium } from "../ui/node_modules/playwright-core/index.mjs";
import { serve } from "../server/gateway.js";
import { start } from "../server/server.js";
import { WebSocket, WebSocketServer } from "../server/node_modules/ws/wrapper.mjs";

const real = process.argv.includes("--server");
const dir = process.argv.slice(2).find((word) => word !== "--server") ?? fileURLToPath(new URL(".", import.meta.url));
const [IAC, SE, SB, DO] = [255, 240, 250, 253];
const PROMPT = "Account Name: ", HEX = /^[0-9a-f]{64}$/;
const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
const credential = randomBytes(16), user = Buffer.from("mabel");
const hash = (text) => createHash("sha256").update(text).digest("base64url");
const tickets = [], received = [], callbacks = [];
let refusal = "";

const listen = async (server, host) => {
    if (!server.listening)
        server.listen(0, host);
    if (!server.listening)
        await once(server, "listening");
    return server.address().port;
};
const bodyOf = async (request) => {
    const chunks = [];
    for await (const chunk of request)
        chunks.push(chunk);
    return Buffer.concat(chunks);
};

// The website: gives out a challenge, checks the passkey's answer to it, and hands out a ticket.
const challenges = new Map();
const website = http.createServer(async (request, response) => {
    const form = await new Response(await bodyOf(request), { headers: { "content-type": request.headers["content-type"] } }).formData();
    const reply = (body, headers = {}) => {
        response.writeHead(200, {
            "access-control-allow-origin": page, "access-control-allow-credentials": "true", "content-type": "application/json", ...headers,
        });
        response.end(JSON.stringify(body));
    };
    if (request.headers.origin !== page)
        return response.writeHead(403).end();
    if (refusal)
        return reply({ ok: false, error: refusal });
    if (form.get("action") === "options") {
        assert.equal(form.get("purpose"), "client");
        const session = randomBytes(8).toString("hex"), challenge = randomBytes(32).toString("base64url");
        challenges.set(session, challenge);
        return reply({ ok: true, options: { publicKey: { challenge, rpId: "localhost", timeout: 1500, userVerification: "preferred" } } },
            { "set-cookie": `session=${session}; HttpOnly; Path=/` });
    }
    const field = (name) => Buffer.from(form.get(name), "base64url");
    const session = /session=(\w+)/.exec(request.headers.cookie)?.[1];
    const said = JSON.parse(field("clientDataJSON"));
    const signed = Buffer.concat([field("authenticatorData"), createHash("sha256").update(field("clientDataJSON")).digest()]);
    const good = form.get("action") === "verify" && said.type === "webauthn.get" && said.origin === page && said.challenge === challenges.get(session)
        && field("id").equals(credential) && field("userHandle").equals(user) && verify("sha256", signed, publicKey, field("signature"));
    challenges.delete(session);
    if (!good)
        return reply({ ok: false, error: "That passkey is not right" });
    const ticket = randomBytes(32).toString("hex");
    tickets.push(ticket);
    reply({ ok: true, ticket, account: "mabel", character: "seahorse" });
});

// The game, for --server: takes a ticket from its gateway, then the name.
const game = net.createServer((socket) => {
    let read = "";
    socket.on("error", () => {});
    socket.on("data", (data) => {
        read += data.toString("latin1");
        const [, ticket, name] = /\xff\xfa\x24.*6 1 ([0-9a-f]{64})\xff\xf0(.*)\r\n/s.exec(read) ?? [];
        if (!ticket)
            return;
        read = "";
        received.push({ ticket, name });
        socket.write(Buffer.concat([Buffer.from([IAC, SB, 36]), Buffer.from("0 0 8 1 passkey"), Buffer.from([IAC, SE])]));
    });
    socket.write(Buffer.concat([Buffer.from([IAC, DO, 36]), Buffer.from(`Welcome.\r\n${PROMPT}`)]));
});

// The stand-in gateway, below another path. The files and their policy come from the real one.
const standIn = (games) => {
    const attempts = new Map();
    const server = http.createServer(async (request, response) => {
        const name = request.url.replace(/^\/mist\//, "");
        if (request.method !== "POST")
            return serve(request, response, name === "desktop" ? "desktop.html" : name, dir, games);
        const reply = (status, body) => {
            response.writeHead(status, { "content-type": "application/json", "cache-control": "no-store" });
            response.end(JSON.stringify(body));
        };
        if (request.headers.origin !== `http://${request.headers.host}` || request.headers["content-type"] !== "application/json")
            return reply(403, {});
        const { id, ...login } = JSON.parse(await bodyOf(request));
        const attempt = attempts.get(id);
        if (!attempt || attempt.code)
            return reply(410, {});
        if (name === "desktop/attempt")
            return reply(200, { name: attempt.game.name, api: attempt.game.passkey.api });
        assert.equal(name, "desktop/finish");
        assert.match(login.ticket, HEX);
        Object.assign(attempt, { login, code: randomBytes(32).toString("hex") });
        reply(200, { port: attempt.port, state: attempt.state, code: attempt.code });
    });
    new WebSocketServer({ server }).on("connection", (ws, request) => {
        const asked = new URL(request.url, "http://gateway").searchParams;
        const id = randomBytes(32).toString("hex");
        const attempt = { game: games.find(({ host }) => host === asked.get("host")) };
        ws.on("close", () => attempts.delete(id));
        ws.on("message", (data) => {
            const { type, code, verifier, ...begin } = JSON.parse(data);
            if (type === "desktop.begin") {
                attempts.set(id, Object.assign(attempt, begin));
                return ws.send(JSON.stringify({ type: "desktop.pending", id, echo: true, gmcp: true }));
            }
            const good = attempt.code && code === attempt.code && hash(verifier) === attempt.challenge;
            if (good)
                received.push({ ticket: attempt.login.ticket, name: `${attempt.login.character}@${attempt.login.account}` });
            ws.send(JSON.stringify({ type: good ? "desktop.accepted" : "desktop.refused" }));
        });
    });
    return server;
};

const api = `http://localhost:${await listen(website, "127.0.0.1")}/passkey`;
const reach = { host: "127.0.0.1", port: await listen(game, "127.0.0.1") };
const HOSTILE = `<img src=x onerror="document.title='owned'">\u202e&amp;${"long".repeat(40)}`;
const games = [
    { name: "Keyed", host: "keyed.example", port: 4000, tls: false, reach, passkey: { api, prompt: PROMPT } },
    { name: HOSTILE, host: "hostile.example", port: 4000, tls: false, reach, passkey: { api, prompt: PROMPT } },
    // The browser would let this website use the passkeys of the page's own domain.
    { name: "Relay", host: "relay.example", port: 4000, tls: false, reach, passkey: { api: api.replace("localhost", "127.0.0.1"), prompt: PROMPT } },
];
const gateway = real ? start({ dir, games, host: "127.0.0.1", port: 0 }) : standIn(games);
const page = `http://localhost:${await listen(gateway, "127.0.0.1")}`;
const site = real ? `${page}/` : `${page}/mist/`;

// What the desktop program does: starts an attempt, and waits at 127.0.0.1 for the browser.
const callback = http.createServer((request, response) => {
    if (request.url.startsWith("/callback"))
        callbacks.push({ host: request.headers.host, url: request.url });
    response.end("Return to M*st");
});
const port = await listen(callback, "127.0.0.1");
const clients = [];
const begin = async (host = "keyed.example") => {
    const ws = new WebSocket(`${site.replace("http", "ws")}?host=${host}&port=4000`);
    clients.push(ws);
    await once(ws, "open");
    const next = async (message) => {
        const answer = new Promise((done) => {
            const take = (data) => {
                const reply = JSON.parse(data);
                if (reply.type === "status")
                    return;
                ws.off("message", take);
                done(reply);
            };
            ws.on("message", take);
        });
        ws.send(JSON.stringify(message));
        return answer;
    };
    const state = randomBytes(32).toString("base64url"), verifier = randomBytes(32).toString("base64url");
    const { type, id } = await next({ type: "desktop.begin", port, state, challenge: hash(verifier) });
    assert.equal(type, "desktop.pending");
    assert.match(id, HEX);
    return { id, state, end: async () => { ws.close(); await once(ws, "close"); }, redeem: (code) => next({ type: "desktop.redeem", code, verifier }) };
};

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
    const context = await browser.newContext({ viewport: { width: 360, height: 640 } });
    const errors = [], said = [];
    let tab, devtools, authenticatorId;
    const newTab = async () => {
        await tab?.close();
        tab = await context.newPage();
        tab.setDefaultTimeout(10000);
        tab.on("pageerror", (error) => errors.push(error.message));
        tab.on("console", (message) => said.push(message.text()));
        devtools = await context.newCDPSession(tab);
        await devtools.send("WebAuthn.enable");
        ({ authenticatorId } = await devtools.send("WebAuthn.addVirtualAuthenticator", { options: {
            protocol: "ctap2", transport: "internal", hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true,
        } }));
    };
    const addPasskey = () => devtools.send("WebAuthn.addCredential", { authenticatorId, credential: {
        credentialId: credential.toString("base64"), isResidentCredential: true, rpId: "localhost", signCount: 1,
        privateKey: privateKey.export({ type: "pkcs8", format: "der" }).toString("base64"), userHandle: user.toString("base64"),
    } });
    const visit = async (id) => {
        await newTab();
        await tab.goto(`${site}desktop#${id}`);
    };
    const button = () => tab.locator("#sign-in");
    const says = (text) => tab.locator("#note[role=status]").filter({ hasText: text }).waitFor();
    // An end: the player has to go back to M*st, and nothing was sent to it.
    const ends = async (text) => {
        await says(text);
        assert.equal(await button().isVisible(), false);
        assert.deepEqual(callbacks, []);
    };
    const addresses = async () => (await devtools.send("Page.getNavigationHistory")).entries.map(({ url }) => url);
    const kept = () => tab.evaluate(() => JSON.stringify([{ ...localStorage }, { ...sessionStorage }, document.cookie, location.href, history.state])
        + document.documentElement.outerHTML);

    // Nothing happens before the click. Without a passkey, or with a refusal, the same page can try again.
    let attempt = await begin();
    await visit(attempt.id);
    await button().waitFor();
    assert.deepEqual(await addresses(), ["about:blank", `${site}desktop`], "the id left the address bar");
    assert.ok(!(await kept()).includes(attempt.id));
    assert.match(await tab.innerText("#ask"), /M\*st on this computer is asking to sign in to Keyed\.\s+Continue only if you just started this in M\*st\./);
    assert.equal(await tab.evaluate(() => document.activeElement.id), "sign-in");
    await tab.waitForTimeout(300);
    assert.equal(challenges.size, 0, "the website was asked before the click");
    await button().click();
    await says("The passkey was cancelled. You can try again.");
    assert.equal(await tab.evaluate(() => document.activeElement.id), "sign-in");
    refusal = "Too many <b>tries</b>";
    await button().click();
    await says("The passkey did not work: Too many <b>tries</b>");
    refusal = "";
    await context.route(api, (route) => route.abort());
    await button().click();
    await says("The game's website could not be reached. You can try again.");
    await context.unroute(api);
    await addPasskey();
    await context.route("**/desktop/finish", (route) => route.abort());
    await button().click();
    await says("This site could not be reached. You can try again.");
    await context.unroute("**/desktop/finish");
    assert.deepEqual(callbacks, []);
    await button().click();
    await tab.getByText("Return to M*st").waitFor();
    assert.equal(callbacks.length, 1);
    const [{ host, url }] = callbacks.splice(0);
    assert.equal(host, `127.0.0.1:${port}`);
    const [, state, code, from] = /^\/callback\?state=([\w-]+)&code=([0-9a-f]{64})&site=([^&]+)$/.exec(url);
    assert.equal(decodeURIComponent(from), site);
    assert.equal(state, attempt.state);
    assert.deepEqual(await addresses(), ["about:blank", `http://127.0.0.1:${port}${url}`], "the page is not behind the callback");
    assert.equal((await attempt.redeem(code)).type, "desktop.accepted");
    assert.deepEqual(received, [{ ticket: tickets.at(-1), name: "seahorse@mabel" }]);

    // One game's website cannot use the passkey of another's, although this website would take it.
    const before = tickets.length;
    await visit((await begin("relay.example")).id);
    await addPasskey();
    await button().click();
    await says("The passkey did not work: the website asked for the passkey of another site");
    assert.equal(tickets.length, before);
    assert.deepEqual(callbacks, []);

    // An attempt works once, and ends with its connection, before the click or after it.
    await visit(attempt.id);
    await ends("This sign-in has expired or was already used. Go back to M*st and press Alt+R.");
    attempt = await begin();
    await visit(attempt.id);
    await addPasskey();
    await button().waitFor();
    await attempt.end();
    await button().click();
    await ends("This sign-in has expired or was already used.");

    // Without a proper id the gateway is not asked. A link opened in the same tab still counts.
    const asked = [];
    context.on("request", (request) => request.method() === "POST" && asked.push(request.url()));
    for (const id of ["", "a".repeat(63), "A".repeat(64), `${"a".repeat(64)}&x=1`, "%3Cimg%20src%3Dx%3E"]) {
        await visit(id);
        await ends("This page only works when M*st opens it.");
        assert.equal(tab.url(), `${site}desktop`);
    }
    assert.deepEqual(asked, []);
    await tab.goto(`${site}desktop#${(await begin()).id}`);
    await button().waitFor();
    assert.equal(tab.url(), `${site}desktop`);

    // Only a proper answer sends the browser on, and the page keeps none of it.
    const answer = { port, state: "s".repeat(43), code: "c".repeat(64) };
    const bad = [{ port: 0 }, { port: 65536 }, { port: `${port}/@example.com` }, { state: `${"s".repeat(42)}&` }, { state: "s".repeat(44) },
        { state: ["s".repeat(43)] }, { code: "C".repeat(64) }, { code: `${answer.code}&x=1` }, { code: ["c".repeat(64)] }];
    for (const { status = 200, body } of [...bad.map((part) => ({ body: JSON.stringify({ ...answer, ...part }) })),
        { body: "null" }, { body: "<p>" }, { status: 400, body: JSON.stringify(answer) }]) {
        await visit((await begin()).id);
        await addPasskey();
        await context.route("**/desktop/finish", (route) => route.fulfill({ status, body, contentType: "application/json" }));
        await button().click();
        await ends("This site could not finish the sign-in. Go back to M*st and press Alt+R.").catch((error) => { throw new Error(`${status} ${body}: ${error.message}`); });
        await context.unroute("**/desktop/finish");
        const all = await kept();
        for (const secret of [tickets.at(-1), "s".repeat(42), "c".repeat(64)])
            assert.ok(!all.includes(secret), "the page kept a secret");
    }

    // The name is only text, and fits on a phone.
    await visit((await begin("hostile.example")).id);
    await button().waitFor();
    assert.equal(await tab.textContent("#game"), HOSTILE);
    assert.equal(await tab.locator("#desktop img").count(), 0);
    assert.equal(await tab.title(), "Sign in – Mist");
    assert.ok(await tab.evaluate(() => document.getElementById("desktop").scrollWidth <= innerWidth), "wider than the phone");

    // A gateway that does not answer, and a browser without passkeys.
    await context.route("**/desktop/attempt", (route) => route.abort());
    await visit((await begin()).id);
    await ends("This site could not be reached. Go back to M*st and press Alt+R.");
    await context.unroute("**/desktop/attempt");
    await context.addInitScript(() => { delete window.PublicKeyCredential; });
    await visit((await begin()).id);
    await ends("This browser cannot use passkeys.");

    assert.deepEqual(errors, []);
    // Chromium itself writes about failed requests; the page writes nothing.
    assert.deepEqual(said.filter((text) => !text.startsWith("Failed to load resource:")), []);
    console.log("desktop passkey page: ok");
}
finally {
    await browser.close();
    for (const ws of clients)
        ws.terminate();
    for (const server of [gateway, website, game, callback]) {
        server.close();
        server.closeAllConnections?.();
    }
    setTimeout(() => process.exit(), 500).unref();
}
