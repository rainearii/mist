"use strict";
// Owns the client. The console is in a frame because it reloads itself after a
// package change, and that must not drop the game.
//
// The client is WebAssembly and runs in worker.js. page.js, in the frame, sends
// the console's requests here through window.mistRequest, and they are passed
// on to the worker. The game comes from games.json. The login form and the
// passkey button are on this page too.
{
    const settings = new URLSearchParams(location.search);
    const worker = new Worker("worker.js");
    const waiting = new Map();
    let last = 0, start, ended = "", running = false;
    const ready = new Promise((resolve) => { start = resolve; });
    const tell = (text) => {
        const notice = document.getElementById("notice");
        notice.textContent = text;
        notice.hidden = false;
    };
    // The login form is here and not in the console, so that a password manager
    // finds it, a package's reload keeps it, and scripts cannot reach it.
    const form = document.getElementById("login"), note = document.getElementById("login-note");
    const { username, password } = form.elements;
    const notes = {
        wait: "Logging in…",
        again: "The game asked for the password again. Check it and try once more.",
        late: "The game did not ask for a password, so yours was not sent.",
        other: "The game is asking for another name's password. Reload this page to use this name.",
    };
    let closed = false, entered = false;
    const play = () => document.querySelector("iframe").contentDocument?.getElementById("line")?.focus();
    const hide = () => {
        const focused = form.contains(document.activeElement);
        form.hidden = true;
        password.value = "";
        if (focused)
            play();
    };
    const lock = (locked) => {
        for (const field of form.querySelectorAll("input, button"))
            field.disabled = locked;
    };
    const offer = (state) => {
        // The client cannot see a passkey login, so its state is out of date until the next connection.
        if (state === "off")
            entered = false;
        if (closed || entered || state === "off" || state === "done") {
            hide();
            // Browsers take a new address without the form as a login that worked.
            if (state === "done") {
                history.replaceState(history.state, "", location.href);
                username.value = "";
            }
            return;
        }
        note.textContent = notes[state] ?? "";
        lock(state === "wait");
        form.hidden = false;
    };
    form.addEventListener("submit", async (event) => {
        event.preventDefault();
        const body = new TextEncoder().encode(JSON.stringify({ type: "login", name: username.value, password: password.value })).buffer;
        password.value = "";
        play();
        const { status } = await window.mistRequest({
            method: "POST", path: "/input", headers: [["content-type", "application/json"]], body,
        }).catch(() => ({ status: 0 }));
        if (status !== 204)
            note.textContent = "That could not be sent.";
    });
    // The website checks the passkey and answers with a ticket that logs in
    // once. The gateway hands that to the game.
    const passkeyButton = document.getElementById("login-passkey");
    const passkeyNotes = {
        early: "The game is not asking for a name now. Reload this page to use a passkey.",
        refused: "The game did not accept the passkey login. Reload this page to try again, or type your password in the game.",
    };
    const passkey = async (api) => {
        const post = async (fields) => {
            const body = new FormData();
            for (const [name, value] of Object.entries(fields))
                body.set(name, value);
            const reply = await (await fetch(api, { method: "POST", body, credentials: "include" })).json();
            if (!reply.ok)
                throw new Error(reply.error || "the website refused it");
            return reply;
        };
        const text = (buffer) => btoa(String.fromCharCode(...new Uint8Array(buffer ?? 0)))
            .replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
        const { publicKey } = (await post({ action: "options", purpose: "client" })).options;
        const challenge = atob(publicKey.challenge.replaceAll("-", "+").replaceAll("_", "/"));
        publicKey.challenge = Uint8Array.from(challenge, (letter) => letter.charCodeAt(0));
        const { rawId, response } = await navigator.credentials.get({ publicKey });
        const { ticket, account, character } = await post({
            action: "verify",
            id: text(rawId),
            clientDataJSON: text(response.clientDataJSON),
            authenticatorData: text(response.authenticatorData),
            signature: text(response.signature),
            userHandle: text(response.userHandle),
        });
        worker.postMessage({ passkey: { ticket, account, character } });
    };
    const offerPasskey = ({ passkey: website }) => {
        if (!website || !window.PublicKeyCredential)
            return;
        passkeyButton.hidden = false;
        passkeyButton.addEventListener("click", async () => {
            lock(true);
            note.textContent = "Waiting for your passkey…";
            try {
                await passkey(website.api);
                note.textContent = notes.wait;
            }
            catch (error) {
                lock(false);
                note.textContent = error.name === "NotAllowedError" ? "Passkey login was cancelled." : `Passkey login failed: ${error.message}`;
            }
        });
    };
    const passkeyResult = (result) => {
        lock(false);
        note.textContent = passkeyNotes[result] ?? "";
        if (result !== "done")
            return;
        entered = true;
        hide();
        play();
    };
    document.getElementById("login-close").addEventListener("click", () => {
        closed = true;
        hide();
    });
    const stop = (reason) => {
        hide();
        ended = reason || "The client has stopped.";
        tell(ended);
        start();
        for (const { reject } of waiting.values())
            reject(new TypeError(ended));
        waiting.clear();
    };
    worker.onmessage = ({ data }) => {
        if (data.ready) {
            running = true;
            return start();
        }
        if (data.login)
            return offer(data.login);
        if (data.passkey)
            return passkeyResult(data.passkey);
        if (data.problem)
            return tell(data.problem);
        if (data.exit !== undefined)
            return stop(data.exit);
        waiting.get(data.id)?.resolve(data);
        waiting.delete(data.id);
    };
    // Reloading and closing hide the page first. Before the client runs there is nothing to save.
    document.addEventListener("visibilitychange", () => {
        if (document.hidden && running)
            worker.postMessage({ flush: true });
    });
    worker.onerror = (event) => stop(event.message);
    const gateway = new URL("gateway", location.href);
    gateway.protocol = location.protocol === "https:" ? "wss:" : "ws:";
    // The games played in this browser, last one first.
    const recent = () => {
        try {
            return JSON.parse(localStorage.getItem("mist-games")) ?? [];
        }
        catch {
            return [];
        }
    };
    const address = ({ host, port }) => `${host}:${port}`;
    const launch = (game) => {
        document.title = `${game.name} – M*st`;
        offerPasskey(game);
        try {
            localStorage.setItem("mist-games", JSON.stringify([address(game), ...recent().filter((other) => other !== address(game))]));
        }
        catch { /* Only the order of the list is lost. */ }
        worker.postMessage({
            gateway: gateway.href,
            profile: `${game.host}_${game.port}`,
            args: [game.host, String(game.port), "--web", "--no-browser"],
        });
        const console = document.querySelector("iframe");
        console.src = "./";
        console.hidden = false;
        // Asks the browser not to clear the profile when it runs out of space.
        navigator.storage?.persist?.();
    };
    const pick = (games) => {
        const fill = (section, some) => {
            section.hidden = !some.length;
            section.querySelector("ul").append(...some.map((game) => {
                const item = document.createElement("li"), link = document.createElement("a"), about = document.createElement("small");
                link.href = "?" + new URLSearchParams({ host: game.host, port: game.port });
                about.textContent = [game.tls ? "TLS" : "Telnet", game.note].filter(Boolean).join(" · ");
                link.append(game.name, about);
                item.append(link);
                return item;
            }));
        };
        const played = recent().map((one) => games.find((game) => address(game) === one)).filter(Boolean);
        fill(document.getElementById("recent"), played);
        fill(document.getElementById("all"), games.filter((game) => !played.includes(game)));
        document.getElementById("games").hidden = false;
    };
    // The server decides which games there are. With one there is nothing to
    // choose, and the address of this page cannot name another.
    fetch("games.json").then((response) => response.json()).then((games) => {
        const asked = address({ host: settings.get("host"), port: settings.get("port") });
        const game = games.length === 1 ? games[0] : games.find((game) => address(game) === asked);
        document.getElementById("login-games").hidden = games.length === 1;
        if (!games.length)
            tell("This site has no game set up yet.");
        else if (game)
            launch(game);
        else
            pick(games);
    }).catch(() => tell("The list of games could not be loaded. Reload this page to try again."));
    // Resolves to {status, headers, body}.
    window.mistRequest = async (request, signal) => {
        await ready;
        signal?.throwIfAborted();
        if (ended)
            throw new TypeError(ended);
        const id = ++last;
        return new Promise((resolve, reject) => {
            waiting.set(id, { resolve, reject });
            signal?.addEventListener("abort", () => {
                waiting.delete(id);
                reject(signal.reason);
            });
            worker.postMessage({ id, ...request }, request.body ? [request.body] : []);
        });
    };
}
