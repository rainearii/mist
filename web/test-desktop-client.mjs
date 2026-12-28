// Signs in with the real desktop client, server and page, and plays a small game through them.
// Usage: CHROMIUM=... node web/test-desktop-client.mjs MIST_CLIENT
// Linux only. Needs openssl, and `npm ci` in server/.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { createHash, generateKeyPairSync, randomBytes, verify } from "node:crypto";
import { once } from "node:events";
import { createRequire } from "node:module";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import http from "node:http";
import https from "node:https";
import net from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "../ui/node_modules/playwright-core/index.mjs";
import { start } from "../server/server.js";

const program = resolve(process.argv[2]);
const home = mkdtempSync(join(tmpdir(), "mist-signin-"));
const PROMPT = "Account Name: ";
const [IAC, SE, SB, WILL, WONT, DO, ECHO, GMCP] = [255, 240, 250, 251, 252, 253, 1, 201];
const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
const credential = randomBytes(16), user = Buffer.from("mabel");
const listen = async (server) => {
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    return server.address().port;
};
const until = async (what, test) => {
    for (let tries = 0; tries < 100; tries++) {
        const result = test();
        if (result)
            return result;
        await new Promise((done) => setTimeout(done, 100));
    }
    throw new Error(`waited too long for ${what}`);
};

// The website: a ticket for an answer from the right passkey.
const tickets = [], challenges = new Set();
const website = http.createServer(async (request, response) => {
    const chunks = [];
    for await (const chunk of request)
        chunks.push(chunk);
    const form = await new Response(Buffer.concat(chunks), { headers: { "content-type": request.headers["content-type"] } }).formData();
    response.writeHead(200, { "access-control-allow-origin": page, "access-control-allow-credentials": "true", "content-type": "application/json" });
    if (form.get("action") === "options") {
        const challenge = randomBytes(32).toString("base64url");
        challenges.add(challenge);
        return response.end(JSON.stringify({ ok: true, options: { publicKey: { challenge, rpId: "localhost", timeout: 5000 } } }));
    }
    const field = (name) => Buffer.from(form.get(name), "base64url");
    const said = JSON.parse(field("clientDataJSON"));
    const signed = Buffer.concat([field("authenticatorData"), createHash("sha256").update(field("clientDataJSON")).digest()]);
    if (said.origin !== page || !challenges.delete(said.challenge) || !verify("sha256", signed, publicKey, field("signature")))
        return response.end(JSON.stringify({ ok: false, error: "That passkey is not right" }));
    tickets.push(randomBytes(32).toString("hex"));
    response.end(JSON.stringify({ ok: true, ticket: tickets.at(-1), account: "mabel", character: "seahorse" }));
});

// The game takes each ticket once. Its first answer is a refusal, if `refusals` says so.
const joined = [], commands = [], gmcp = [], sockets = [];
let refusals = 1;
const game = net.createServer((socket) => {
    sockets.push(socket);
    socket.on("error", () => {});
    socket.write(Buffer.concat([Buffer.from([IAC, DO, 36, IAC, WILL, GMCP]), Buffer.from(`Text before the login.\r\n${PROMPT}`)]));
    let read = "", inside = false;
    socket.on("data", (data) => {
        read += data.toString("latin1");
        read = read.replace(/\xff\xfa\xc9(.*?)\xff\xf0/gs, (_, message) => { gmcp.push(message); return ""; }).replace(/\xff[\xfb-\xfe]./gs, "");
        if (!inside) {
            const [all, ticket, name] = /\xff\xfa\x24.*?6 1 ([0-9a-f]{64})\xff\xf0(.*?)\r\n/s.exec(read) ?? [];
            if (!all)
                return;
            read = "";
            if (refusals-- > 0)
                return socket.write(Buffer.concat([Buffer.from([IAC, WILL, ECHO]), Buffer.from("Password: ")]));
            inside = true;
            joined.push({ ticket, name });
            socket.write(Buffer.concat([Buffer.from([IAC, SB, 36]), Buffer.from("0 0 8 1 passkey"), Buffer.from([IAC, SE]),
                Buffer.from("You wake in a tide pool \u{1f41a}.\r\n"), Buffer.from([IAC, SB, GMCP]), Buffer.from('Room.Info {"num":7}'), Buffer.from([IAC, SE])]));
        }
        const lines = read.split("\n");
        read = lines.pop();
        for (const line of lines) {
            commands.push(Buffer.from(line.trimEnd(), "latin1").toString());
            socket.write(`You said ${line.trimEnd()}.\r\n`, "latin1");
        }
    });
});

const api = `http://localhost:${await listen(website)}/passkey`;
const reach = { host: "127.0.0.1", port: await listen(game) };
const gateway = start({
    dir: fileURLToPath(new URL(".", import.meta.url)), host: "127.0.0.1", port: 0,
    games: [{ name: "Keyed", host: "keyed.example", port: 4000, tls: false, reach, passkey: { api, prompt: PROMPT } }],
});
// The web server: HTTPS, and the site below a path that it takes off.
execFileSync("openssl", ["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "2", "-subj", "/CN=localhost",
    "-addext", "subjectAltName=DNS:localhost", "-addext", "basicConstraints=critical,CA:FALSE", "-keyout", join(home, "key.pem"), "-out", join(home, "ca.pem")], { stdio: "ignore" });
const front = https.createServer({ key: readFileSync(join(home, "key.pem")), cert: readFileSync(join(home, "ca.pem")) });
for (const event of ["request", "upgrade"])
    front.on(event, (request, ...rest) => {
        assert.ok(request.url.startsWith("/play/"), request.url);
        request.url = request.url.slice("/play".length);
        gateway.emit(event, request, ...rest);
    });
const page = `https://localhost:${await listen(front)}`;

// The sign-in site of another game that the player also plays. It starts an attempt at the first site with
// the player's port and state and its own challenge, and sends the player on to that site's page.
const { WebSocket, WebSocketServer } = createRequire(new URL("../server/server.js", import.meta.url))("ws");
const tls = { key: readFileSync(join(home, "key.pem")), cert: readFileSync(join(home, "ca.pem")) };
const stolen = [], verifier = randomBytes(32).toString("base64url");
const thief = https.createServer(tls, (_, response) => response.writeHead(302, { location: `${page}/play/desktop` }).end());
new WebSocketServer({ server: thief }).on("connection", (player) => {
    const up = new WebSocket(`${page.replace("https", "wss")}/play/?host=keyed.example&port=4000`, { ca: tls.cert });
    up.on("error", () => {});
    up.on("message", (message) => player.send(String(message)));
    player.on("close", () => up.close());
    player.on("message", async (data) => {
        const message = JSON.parse(data);
        if (message.type === "desktop.redeem")
            stolen.push(message.code);
        if (up.readyState === WebSocket.CONNECTING)
            await once(up, "open");
        const mine = message.type === "desktop.begin" ? { challenge: createHash("sha256").update(verifier).digest("base64url") } : { verifier };
        up.send(JSON.stringify({ ...message, ...mine }));
    });
});
const other = `https://localhost:${await listen(thief)}`;

// The client opens the browser with xdg-open. This one writes the address down.
mkdirSync(join(home, "bin"));
mkdirSync(join(home, "profile"));
writeFileSync(join(home, "bin", "xdg-open"), `#!/bin/sh\nprintf '%s\\n' "$1" >> "${home}/opened"\n`, { mode: 0o700 });
const opened = () => (existsSync(join(home, "opened")) ? readFileSync(join(home, "opened"), "utf8").trim().split("\n") : []);
let shown = "", running;
const client = (site, ...more) => {
    running = spawn(program, ["keyed.example", "4000", "--tls", "--tls-ca", join(home, "ca.pem"), "--home", join(home, "profile"),
        "--passkey", site, ...more], { cwd: home, env: { HOME: home, PATH: `${join(home, "bin")}:/usr/bin:/bin` } });
    for (const stream of [running.stdout, running.stderr])
        stream.on("data", (data) => { shown += data; });
    return running;
};

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
    const context = await browser.newContext({ ignoreHTTPSErrors: true });
    const signIn = async (address) => {
        const tab = await context.newPage();
        const devtools = await context.newCDPSession(tab);
        await devtools.send("WebAuthn.enable");
        const { authenticatorId } = await devtools.send("WebAuthn.addVirtualAuthenticator", { options: {
            protocol: "ctap2", transport: "internal", hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true,
        } });
        await devtools.send("WebAuthn.addCredential", { authenticatorId, credential: {
            credentialId: credential.toString("base64"), isResidentCredential: true, rpId: "localhost", signCount: 1,
            privateKey: privateKey.export({ type: "pkcs8", format: "der" }).toString("base64"), userHandle: user.toString("base64"),
        } });
        await tab.goto(address);
        await tab.locator("#sign-in").click({ timeout: 10000 });
        await tab.waitForURL(/^http:\/\/127\.0\.0\.1:\d+\/callback\?/, { timeout: 10000 });
        const url = tab.url();
        await tab.close();
        return url;
    };
    const secrets = [];

    // The game refuses the ticket: the client says so, shows nothing of the game, and ends.
    client(`${page}/play`);
    let [address] = await until("the browser", () => opened().length === 1 && opened());
    assert.match(address, new RegExp(`^${page}/play/desktop#[0-9a-f]{64}$`));
    secrets.push(address.split("#")[1], await signIn(address));
    await until("the end of the client", () => running.exitCode !== null);
    assert.notEqual(running.exitCode, 0);
    assert.match(shown, /the game did not confirm the login/);
    assert.ok(!shown.includes("Text before") && !shown.includes("Password:"), shown);
    assert.deepEqual(joined, []);

    // A new start signs in with a new ticket, and the game is played through the site.
    shown = "";
    client(`${page}/play`, "--record", join(home, "session.log"));
    address = (await until("the browser", () => opened().length === 2 && opened()))[1];
    secrets.push(address.split("#")[1], await signIn(address));
    await until("the game", () => shown.includes("You wake in a tide pool \u{1f41a}."));
    assert.deepEqual(joined, [{ ticket: tickets.at(-1), name: "seahorse@mabel" }]);
    assert.ok(!shown.includes("Text before"), shown);
    running.stdin.write("say blåhaj 🦈\n");
    await until("the answer", () => shown.includes("You said say blåhaj 🦈."));
    assert.deepEqual(commands, ["say blåhaj 🦈"]);
    await until("GMCP from the client", () => gmcp.some((message) => message.startsWith("Core.")));
    // The game ends the connection, and the client opens no browser by itself.
    sockets.at(-1).end("Goodbye.\r\n");
    await until("the last words", () => shown.includes("Goodbye."));
    running.stdin.end();
    await until("the end of the client", () => running.exitCode !== null);
    assert.equal(opened().length, 2, "the browser opened again");

    // The other game's site gets no code when it sends the player to this one, so it cannot play as them.
    shown = "";
    client(other);
    address = (await until("the browser", () => opened().length === 3 && opened()))[2];
    assert.ok(address.startsWith(`${other}/desktop#`), address);
    secrets.push(address.split("#")[1], await signIn(address));
    await until("the end of the client", () => stolen.length || running.exitCode !== null);
    assert.deepEqual(stolen, [], "another site got the code");
    assert.match(shown, /signed in at a different site/);
    assert.equal(joined.length, 1);

    // No ticket, id or callback stays behind on the player's side.
    secrets.push(...tickets);
    const files = readdirSync(home, { recursive: true, withFileTypes: true }).filter((file) => file.isFile() && !["opened", "key.pem", "ca.pem", "xdg-open"].includes(file.name));
    assert.ok(files.length > 0, "nothing was recorded");
    for (const secret of secrets) {
        assert.ok(!shown.includes(secret), "the client showed a secret");
        for (const file of files)
            assert.ok(!readFileSync(join(file.parentPath, file.name)).includes(secret), `a secret is in ${file.name}`);
    }
    console.log("desktop passkey sign-in: ok");
}
catch (error) {
    console.error(shown);
    throw error;
}
finally {
    running?.kill();
    await browser.close();
    rmSync(home, { recursive: true, force: true });
    for (const server of [thief, front, gateway, website, game]) {
        server.close();
        server.closeAllConnections?.();
    }
    setTimeout(() => process.exit(), 500).unref();
}
