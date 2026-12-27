// Logs in to a small game with a passkey, through the real server/gateway.js.
// Usage: CHROMIUM=... node web/test-passkey.mjs FOLDER
// FOLDER is from tools/webpage.py. Needs `npm ci` in server/.
import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, randomBytes, verify } from "node:crypto";
import { once } from "node:events";
import http from "node:http";
import net from "node:net";
import { chromium } from "../ui/node_modules/playwright-core/index.mjs";
import { start } from "../server/server.js";

const [IAC, SE, SB, WILL, WONT] = [255, 240, 250, 251, 252];
const PROMPT = "Account Name: ";
const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
const credential = randomBytes(16), user = Buffer.from("mabel");
const tickets = [], redeemed = [], lines = [];
let refusal = "", expired = false;

// The website: gives out a challenge, checks the passkey's answer to it, and hands out a ticket.
const challenges = new Map();
const website = http.createServer(async (request, response) => {
    const chunks = [];
    for await (const chunk of request)
        chunks.push(chunk);
    const form = await new Response(Buffer.concat(chunks), { headers: { "content-type": request.headers["content-type"] } }).formData();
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

// The game: takes a ticket from its gateway, then the name.
const game = net.createServer((socket) => {
    let read = Buffer.alloc(0), ticket = null, state = "name";
    socket.on("error", () => {});
    socket.on("data", (data) => {
        read = Buffer.concat([read, data]);
        let end;
        while ((end = read.indexOf("\n")) >= 0) {
            const text = read.subarray(0, end).toString("latin1");
            read = read.subarray(end + 1);
            ticket = /\xff\xfa\x24.*6 1 ([0-9a-f]{64})\xff\xf0/s.exec(text)?.[1] ?? ticket;
            const line = text.replace(/\xff\xfa.*?\xff\xf0/gs, "").replace(/\xff[\xfb-\xfe]./gs, "").trim();
            lines.push(line);
            if (state === "in" && line === "account") {
                // Asks for the old password, and later for a new one.
                const ask = Buffer.from([IAC, WILL, 1]);
                socket.write(ask);
                setTimeout(() => socket.write(Buffer.from([IAC, WONT, 1])), 700);
                setTimeout(() => socket.write(Buffer.concat([Buffer.from("New password: "), ask])), 2500);
                setTimeout(() => socket.write(Buffer.from([IAC, WONT, 1])), 4000);
            }
            else if (state === "in")
                socket.write(`You typed ${line}.\r\n`);
            else if (ticket && ticket === tickets.at(-1) && !redeemed.includes(ticket) && !expired && line === "seahorse@mabel") {
                redeemed.push(ticket);
                state = "in";
                socket.write(Buffer.concat([Buffer.from([IAC, SB, 36]), Buffer.from("0 0 8 1 passkey"), Buffer.from([IAC, SE]), Buffer.from("Hello Seahorse.\r\n")]));
            }
            else
                socket.write(Buffer.concat([Buffer.from("Account Password: "), Buffer.from([IAC, WILL, 1])]));
        }
    });
    socket.write(`Welcome.\r\n${PROMPT}`);
});

const listen = async (server, host) => {
    if (!server.listening)
        server.listen(0, host);
    if (!server.listening)
        await once(server, "listening");
    return server.address().port;
};
const api = `http://localhost:${await listen(website, "127.0.0.1")}/passkey`;
const reach = { host: "127.0.0.1", port: await listen(game, "127.0.0.1") };
const games = [
    { name: "Keyed", host: "keyed.example", port: 4000, tls: false, reach, passkey: { api, prompt: PROMPT } },
    { name: "Plain", host: "plain.example", port: 4000, tls: false, reach },
];
const gateway = start({ dir: process.argv[2], games, host: "127.0.0.1", port: 0 });
const page = `http://localhost:${await listen(gateway, "127.0.0.1")}`;

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
    const tab = await (await browser.newContext({ viewport: { width: 1200, height: 800 } })).newPage();
    tab.setDefaultTimeout(15000);
    const errors = [];
    tab.on("pageerror", (error) => errors.push(error.message));
    tab.on("console", (message) => message.type() === "error" && errors.push(message.text()));
    const devtools = await tab.context().newCDPSession(tab);
    await devtools.send("WebAuthn.enable");
    const { authenticatorId } = await devtools.send("WebAuthn.addVirtualAuthenticator", { options: {
        protocol: "ctap2", transport: "internal", hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true,
    } });
    const button = tab.locator("#login-passkey"), form = tab.locator("#login"), note = tab.locator("#login-note");
    const play = async (host) => {
        await tab.goto(`${page}/play.html?host=${host}&port=4000`);
        const frame = await (await tab.waitForSelector("iframe")).contentFrame();
        await frame.locator("#line:enabled").waitFor();
        await frame.getByText(PROMPT.trim()).first().waitFor();
        await form.waitFor();
        return frame;
    };
    const says = async (text) => {
        await note.filter({ hasText: text }).waitFor();
        assert.equal(await form.isVisible(), true);
        assert.equal(await tab.isEnabled("#login [name=password]"), true, "the password still works");
    };

    // Only a game that takes passkeys offers them.
    await play("plain.example");
    assert.equal(await button.isVisible(), false);

    // Without a passkey, and with one that the website does not want, nothing reaches the game.
    let frame = await play("keyed.example");
    await button.click();
    await says("Passkey login was cancelled.");
    refusal = "Too many tries";
    await button.click();
    await says("Passkey login failed: Too many tries");
    refusal = "";
    await devtools.send("WebAuthn.addCredential", { authenticatorId, credential: {
        credentialId: credential.toString("base64"), isResidentCredential: true, rpId: "localhost", signCount: 1,
        privateKey: privateKey.export({ type: "pkcs8", format: "der" }).toString("base64"), userHandle: user.toString("base64"),
    } });
    assert.deepEqual(lines, []);

    // The same page can try again, and is in the game after it.
    await button.click();
    await frame.getByText("Hello Seahorse.").first().waitFor();
    await form.waitFor({ state: "hidden" });
    assert.deepEqual(redeemed, tickets);
    assert.deepEqual(lines, ["seahorse@mabel"]);
    assert.equal(await tab.evaluate(() => document.activeElement.tagName), "IFRAME", "typing goes to the game");
    await frame.fill("#line", "look");
    await frame.press("#line", "Enter");
    await frame.getByText("You typed look.").first().waitFor();
    // Password questions in the game do not bring the form back.
    await frame.fill("#line", "account");
    await frame.press("#line", "Enter");
    await frame.getByText("New password:").first().waitFor();
    await frame.locator("#line[type=password]:enabled").waitFor();
    await tab.waitForTimeout(500);
    assert.equal(await form.isVisible(), false);
    await frame.locator("#line:not([type=password]):enabled").waitFor();

    // The ticket stays between the website, the page and the gateway.
    await frame.press("#line", "Control+r");
    await frame.locator("#recall-list [role=option]").first().waitFor();
    assert.deepEqual((await frame.locator("#recall-list [role=option]").allInnerTexts()).map((text) => text.trim()).sort(), ["account", "look"]);
    await frame.press("#recall-filter", "Escape");
    const kept = await tab.evaluate(async () => {
        let all = JSON.stringify([{ ...localStorage }, { ...sessionStorage }]) + document.documentElement.outerHTML
            + document.querySelector("iframe").contentDocument.documentElement.outerHTML;
        for (const { name } of await indexedDB.databases()) {
            const db = await new Promise((done) => { indexedDB.open(name).onsuccess = (event) => done(event.target.result); });
            for (const store of db.objectStoreNames)
                for (const { contents } of await new Promise((done) => {
                    db.transaction(store).objectStore(store).getAll().onsuccess = (event) => done(event.target.result);
                }))
                    all += contents ? new TextDecoder("latin1").decode(contents) : "";
            db.close();
        }
        return all;
    });
    assert.ok(kept.includes("Hello Seahorse."), "the page was read");
    assert.ok(!kept.includes(tickets[0]), "the ticket was kept");

    // A ticket that the game does not take leaves its password question.
    expired = true;
    frame = await play("keyed.example");
    await button.click();
    await says("The game did not accept the passkey login.");
    await frame.locator("#line[type=password]:enabled").waitFor();
    expired = false;

    // Once the player has answered the prompt by hand, a ticket is not sent.
    frame = await play("keyed.example");
    lines.length = 0;
    await frame.fill("#line", "mabel");
    await frame.press("#line", "Enter");
    await frame.locator("#line[type=password]:enabled").waitFor();
    await button.click();
    await says("The game is not asking for a name now.");
    assert.deepEqual(lines, ["mabel"]);
    assert.deepEqual(errors, []);
    console.log("passkey login: ok");
}
finally {
    await browser.close();
    for (const server of [gateway, website, game]) {
        server.close();
        server.closeAllConnections?.();
    }
    setTimeout(() => process.exit(), 500).unref();
}
