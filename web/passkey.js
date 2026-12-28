"use strict";
// Passkey login for play.js and desktop.js. The website at `api` checks the
// passkey and answers with a ticket that logs in once.
const passkeyTicket = async (api) => {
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
    // The website gets an answer that is good at the passkey's own domain. Without this
    // check one listed game's website could ask for a passkey of another, and use it there.
    const site = new URL(api).hostname, domain = publicKey.rpId ?? location.hostname;
    if (site !== domain && !site.endsWith(`.${domain}`))
        throw new Error("the website asked for the passkey of another site");
    // They have no use here, and `appid` names a second domain.
    delete publicKey.extensions;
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
    return { ticket, account, character };
};
