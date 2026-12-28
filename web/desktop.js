"use strict";
// Signs in the M*st program on this computer with a passkey. M*st opens this
// page with the id of its attempt after the #. The gateway swaps the passkey's
// ticket for a code, and the page hands that to M*st at 127.0.0.1. It adds its own
// address: M*st only takes a code from the site that the player chose there.
{
    const id = location.hash.slice(1);
    history.replaceState(null, "", location.pathname + location.search);
    // A link opened in this tab only changes the part after the #.
    addEventListener("hashchange", () => location.reload());

    const ask = document.getElementById("ask"), button = document.getElementById("sign-in");
    const note = document.getElementById("note");
    const GONE = "This sign-in has expired or was already used. Go back to M*st and press Alt+R.";
    const FAILED = "This site could not finish the sign-in. Go back to M*st and press Alt+R.";
    const stop = (text) => {
        ask.hidden = true;
        note.textContent = text;
    };
    const again = (text) => {
        button.disabled = false;
        button.focus();
        note.textContent = text;
    };
    const post = (path, body) => fetch(`desktop/${path}`, {
        method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body), redirect: "error",
    });
    const problem = (error) => {
        if (error.name === "NotAllowedError")
            return "The passkey was cancelled. You can try again.";
        // What fetch and a reply that is not JSON throw.
        if (error instanceof TypeError || error instanceof SyntaxError)
            return "The game's website could not be reached. You can try again.";
        return `The passkey did not work: ${error.message}`;
    };

    const signIn = async (api) => {
        button.disabled = true;
        note.textContent = "Waiting for your passkey…";
        let login, reply;
        try {
            login = await passkeyTicket(api);
        }
        catch (error) {
            return again(problem(error));
        }
        note.textContent = "Signing in…";
        try {
            reply = await post("finish", { id, ...login });
        }
        catch {
            return again("This site could not be reached. You can try again.");
        }
        if (reply.status === 410)
            return stop(GONE);
        const { port, state, code } = await reply.json().catch(() => null) ?? {};
        if (!reply.ok || !Number.isInteger(port) || port < 1 || port > 65535
            || typeof state !== "string" || !/^[\w-]{43}$/.test(state)
            || typeof code !== "string" || !/^[0-9a-f]{64}$/.test(code))
            return stop(FAILED);
        stop("Going back to M*st…");
        const site = encodeURIComponent(new URL(".", location.href).href);
        location.replace(`http://127.0.0.1:${port}/callback?state=${state}&code=${code}&site=${site}`);
    };

    const open = async () => {
        if (!/^[0-9a-f]{64}$/.test(id))
            return stop("This page only works when M*st opens it. Start signing in from M*st, or press Alt+R there.");
        if (!window.PublicKeyCredential)
            return stop("This browser cannot use passkeys. Make another browser your default, then go back to M*st and press Alt+R.");
        const reply = await post("attempt", { id }).catch(() => null);
        if (!reply)
            return stop("This site could not be reached. Go back to M*st and press Alt+R.");
        if (reply.status === 410)
            return stop(GONE);
        const { name, api } = await reply.json().catch(() => null) ?? {};
        if (!reply.ok || typeof name !== "string" || typeof api !== "string")
            return stop(FAILED);
        document.getElementById("game").textContent = name;
        button.addEventListener("click", () => signIn(api));
        ask.hidden = false;
        button.focus();
    };
    open();
}
