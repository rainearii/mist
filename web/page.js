"use strict";
// Runs before the console's own scripts and answers their requests from the
// client that play.js runs. Bundled files still come from the web server.
if (window === parent)
    location.replace("play.html" + location.search);
else {
    const local = new Set(["/state", "/input", "/display", "/theme", "/art", "/map-image", "/audio", "/movie", "/atlas", "/map-copy",
        "/map-shaders", "/package-fonts", "/packages", "/package-review", "/package-catalogue", "/automation", "/font-packs", "/mcp-settings",
        "/scrollback", "/forget-history", "/map-games", "/notepad", "/package-export", "/tour",
        "/variables"]);
    // The worker puts the real key on each request, so the page never has it.
    Object.defineProperty(window, "mistBoot", {
        configurable: true,
        // This one only tells what belongs to this game and player: another one in the same browser tab gets another.
        value: { token: parent.mistPage ??= Array.from(crypto.getRandomValues(new Uint8Array(32)), (byte) => byte.toString(16).padStart(2, "0")).join(""), packages: history.state?.packages === true },
    });
    // The most a package may have here: MAX_LOCAL_ARCHIVE of mud-package on 32 bits.
    document.documentElement.dataset.packageMebibytes = "768";
    history.replaceState(null, "", location.pathname);
    const network = window.fetch.bind(window);
    window.fetch = async (input, init) => {
        const request = new Request(input, init);
        const url = new URL(request.url);
        if (url.origin !== location.origin || !local.has(url.pathname))
            return network(request);
        const { status, headers, body } = await parent.mistRequest({
            method: request.method,
            path: url.pathname + url.search,
            headers: [...request.headers],
            body: request.method === "GET" ? undefined : await request.arrayBuffer(),
        }, request.signal);
        return new Response(status === 204 || status === 304 ? null : body, { status, headers });
    };
}
